'use strict';
// Lets Node servers work inside the macOS sandbox, where nothing may listen: a rule that allowed it
// could not keep others on the network out. pi and all that it starts load this file through
// NODE_OPTIONS=--import=file://<this file>. (--require would stop Node in every folder without a
// package.json above it.)
//
// listen() on a TCP port holds a few connections to PieCrust's proxy instead: GET /serve/<port> is
// answered with 101, and the connection waits. One byte 0x01 says that a client is on it, and all
// that follows is the client's connection. connect() to another port of loopback, which the sandbox
// closes too, asks the proxy for the same server with CONNECT.
//
// It opens nothing: without it servers fail, and code that goes around it meets the sandbox and
// the proxy. An error while it loads would stop pi, so nothing here runs before it is needed.
const net = require('node:net');
const tls = require('node:tls');
const cluster = require('node:cluster');
const { randomBytes, randomInt } = require('node:crypto');
const { errno } = require('node:os').constants;
const { syncBuiltinESMExports } = require('node:module');

// Connections that wait for clients at once. The proxy takes 8 for a port.
const POOL = 4;
// The proxy keeps a port for 1 s after clients took all that waited, also if its server died.
const KEPT = 1100;
let proxy;
try { proxy = new URL(process.env.HTTPS_PROXY || process.env.https_proxy); } catch {}
if (proxy?.hostname === '127.0.0.1' && proxy.password) install(Number(proxy.port), decodeURIComponent(proxy.password));

// What Node takes for a port, or NaN.
function number(given) {
  const port = typeof given === 'number' || (typeof given === 'string' && given.trim()) ? Number(given) : NaN;
  return Number.isInteger(port) && port >= 0 && port < 65536 ? port : NaN;
}

// What listen() was asked for. null if that is no TCP port, or a bad one: Node says so itself.
function parse(args) {
  const rest = [...args];
  const callback = typeof rest.at(-1) === 'function' ? rest.pop() : undefined;
  const [first, second] = rest;
  let options;
  if (first === undefined || first === null) options = { port: 0 };
  else if (typeof first === 'object') {
    if (first._handle || typeof first.fd === 'number' || !('port' in first)) return null;
    options = first;
  } else if (typeof first === 'number' || typeof first === 'string') {
    options = { port: first, host: typeof second === 'string' ? second : undefined };
  } else return null;
  const port = number(options.port ?? 0);
  if (Number.isNaN(port)) return null;
  return { port, host: options.host, signal: options.signal, callback };
}

// The ports in PIECRUST_LOOPBACK_PORTS are the policy's: they are open, and lead to the user's
// machine. A socket with 'onread' is left to the sandbox, which refuses it: it would give the
// proxy's answer to the program.
// 'connecting' stays true until the proxy has answered, so what is written meanwhile waits in Node.
function reach(at, token, mine) {
  const connect = net.Socket.prototype.connect;
  const direct = new Set([at, ...String(process.env.PIECRUST_LOOPBACK_PORTS ?? '').split(',').map(Number)]);
  const local = new Set(['localhost', '127.0.0.1', '::1', '0.0.0.0', '::']);
  const basic = `Basic ${Buffer.from(`piecrust:${token}`).toString('base64')}`;
  const readsItself = (socket) => Object.getOwnPropertySymbols(socket).some((name) => name.description === 'kBuffer' && socket[name]);
  const asking = new WeakSet(); // sockets the proxy has not answered yet
  // Those that are no such port at all go to Node too, for its own error.
  const passes = ({ path, port, host }) => path || !(number(port) > 0) || direct.has(Number(port)) || !local.has(host || 'localhost');

  // TLS takes the handle of a socket at once, and would read the proxy's answer. So it is given one
  // that shows none, and reads what the socket itself hands out.
  const secure = tls.connect;
  tls.connect = function (...args) {
    const [first, callback] = net._normalizeArgs(args);
    const options = { ...first, ...args.slice(1, 3).find((arg) => arg && typeof arg === 'object') };
    const given = options.socket;
    if (given ? !asking.has(given) : options.onread || passes(options)) return secure.apply(this, args);
    const socket = given ?? new net.Socket();
    const handle = socket._handle;
    socket._handle = null;
    const wrapped = secure.call(this, { ...options, socket }, callback ?? undefined);
    socket._handle = handle;
    if (given) return wrapped;
    if (options.timeout) wrapped.setTimeout(options.timeout);
    socket.once('ready', () => wrapped.emit('ready')).connect(options);
    return wrapped;
  };
  syncBuiltinESMExports();

  net.Socket.prototype.connect = function (...args) {
    const [options, callback] = Array.isArray(args[0]) ? args[0] : net._normalizeArgs(args);
    if (passes(options) || this.encrypted || readsItself(this)) return connect.apply(this, args);
    const port = Number(options.port), host = options.host || 'localhost';
    const { emit, push } = this;
    let head = Buffer.alloc(0);
    const done = () => { this.emit = emit; this.push = push; asking.delete(this); };
    const refuse = (code) => {
      done();
      this.destroy(Object.assign(new Error(`connect ${code} ${host}:${port}`), { code, errno: -errno[code], syscall: 'connect', address: host, port }));
    };
    const go = () => {
      asking.add(this);
      this.emit = function (event, ...rest) {
        if (event === 'ready') return false;
        if (event === 'close') done(); // destroyed meanwhile, and maybe used again
        if (event !== 'connect') return emit.call(this, event, ...rest);
        this._writeGeneric(false, `CONNECT localhost:${port} HTTP/1.1\r\nHost: localhost:${port}\r\nProxy-Authorization: ${basic}\r\n\r\n`, 'latin1', () => {});
        this.connecting = true;
        this._handle.reading = true;
        this._handle.readStart();
        return true;
      };
      this.push = function (chunk, encoding) {
        if (chunk === null) return refuse('ECONNRESET'), false;
        head = Buffer.concat([head, chunk]);
        const end = head.indexOf('\r\n\r\n');
        if (end < 0) return true;
        if (head.toString('latin1', 9, 12) !== '200') return refuse('ECONNREFUSED'), true;
        done();
        this.connecting = false;
        this.emit('connect');
        this.emit('ready');
        if (head.length > end + 4) this.push(head.subarray(end + 4));
        return true;
      };
      connect.call(this, { ...options, host: '127.0.0.1', port: at }, callback);
    };
    // A server of this process has its address before the proxy knows it (listen(0), then connect at once).
    const early = () => mine.get(port)?._handle?.up === false;
    if (!early()) return go(), this;
    let gone = false;
    const wait = () => { if (!gone) early() ? setTimeout(wait, 2) : go(); };
    this._undestroy(); // it may have been used before
    this.connecting = true;
    this.once('close', () => { gone = true; });
    wait();
    return this;
  };
}

function install(at, token) {
  // Programs do not share a port by accident, but the workers of a cluster do on purpose.
  const owner = (cluster.isWorker && process.env.PIECRUST_SERVE_OWNER) || randomBytes(16).toString('hex');
  if (!cluster.isWorker) process.env.PIECRUST_SERVE_OWNER = owner;
  const mine = new Map(); // port -> server, this process
  const pool = cluster.isWorker ? 1 : POOL;
  const listen = net.Server.prototype.listen;
  reach(at, token, mine);
  // As Node does it: a worker that is let go stops to listen, and ends when its last client leaves.
  cluster.worker?.once('disconnect', () => { for (const server of mine.values()) server.close(); });

  net.Server.prototype.listen = function (...args) {
    const want = parse(args);
    if (!want || this._handle) return listen.apply(this, args);
    if (want.callback) this.once('listening', want.callback);
    serve(this, want);
    if (want.signal?.aborted) process.nextTick(() => this.close());
    else want.signal?.addEventListener('abort', () => this.close(), { once: true });
    return this;
  };

  function serve(server, { port: asked, host }) {
    const address = !host ? '::' : host === 'localhost' ? '::1' : host;
    const family = net.isIPv6(address) ? 'IPv6' : 'IPv4';
    const waiting = new Set(); // connections without a client, and timers for the next ones
    let port = asked || randomInt(49152, 65536);
    let referenced = !server._unref;
    let listening = false;
    let tries = 0;
    const started = performance.now();
    const handle = {
      getsockname(out) { Object.assign(out, { address, family, port }); return 0; },
      up: false,
      ref() { referenced = true; for (const s of waiting) s.ref(); },
      unref() { referenced = false; if (listening) for (const s of waiting) s.unref(); },
      close() {
        if (mine.get(port) === server) mine.delete(port);
        for (const s of waiting) s.destroy?.();
        waiting.clear();
      },
    };
    server._handle = handle;

    function fail(code) {
      if (server._handle !== handle) return;
      handle.close();
      server._handle = null;
      const text = code === 'EADDRINUSE' ? 'address already in use' : 'proxy refused';
      server.emit('error', Object.assign(new Error(`listen ${code}: ${text} ${address}:${port}`), { code, errno: -errno[code], syscall: 'listen', address, port }));
    }
    function taken() {
      // A server that is started again at once must not find its own port taken.
      if (asked && !listening && performance.now() - started < KEPT) return later(50);
      if (asked || listening) return fail('EADDRINUSE');
      handle.close();
      port = randomInt(49152, 65536);
      claim();
    }
    function claim() {
      if (mine.has(port)) return asked ? void process.nextTick(fail, 'EADDRINUSE') : void ((port = randomInt(49152, 65536)), claim());
      mine.set(port, server);
      dial();
    }
    function later(ms) {
      const timer = setTimeout(() => { waiting.delete(timer); dial(); }, ms);
      waiting.add(timer);
      if (listening && !referenced) timer.unref();
    }

    function dial() {
      if (server._handle !== handle) return;
      const socket = new net.Socket({ allowHalfOpen: server.allowHalfOpen });
      waiting.add(socket);
      if (!referenced && listening) socket.unref();
      let head = Buffer.alloc(0);
      let failure = 'ECONNRESET';
      const onError = (error) => { failure = error.code; };
      const lost = () => {
        if (!waiting.delete(socket)) return;
        socket.destroy();
        if (!listening) return fail(failure);
        later(100);
      };
      const drop = () => {
        waiting.delete(socket);
        socket.off('data', read).off('error', onError).off('end', lost).off('close', lost);
      };
      const refused = (status) => {
        drop();
        socket.destroy();
        // 403: a port of the policy, or of a listener outside.
        if (status === 409 || (status === 403 && !asked && !listening && tries++ < 10)) return taken();
        // 503: a limit of the proxy. Those of a server that has just closed may still count.
        if (status === 503 && (listening || tries++ < 10)) return later(listening ? 100 : 20);
        fail(status === 503 ? 'ENOBUFS' : 'EACCES');
      };
      const read = (chunk) => {
        head = Buffer.concat([head, chunk]);
        const end = head.indexOf('\r\n\r\n');
        if (end < 0) return;
        const status = Number(head.toString('latin1', 9, 12));
        if (status !== 101) return refused(status);
        if (!listening) {
          listening = handle.up = true;
          for (let i = 1; i < pool; i++) dial();
          // Node's own word to the primary, which tells it on as 'listening'.
          if (cluster.isWorker && process.connected) process.send({ cmd: 'NODE_CLUSTER', act: 'listening', addressType: host && family === 'IPv6' ? 6 : 4, address: host ? address : null, port });
          server.emit('listening');
          if (!referenced) handle.unref();
        }
        const rest = head.subarray(end + 4);
        if (!rest.length || !waiting.has(socket)) return; // nobody yet, or closed by a 'listening' handler
        if (rest[0] !== 1) return void socket.destroy(); // not this protocol: 'close' dials again
        drop();
        dial();
        accept(server, socket, rest.subarray(1));
      };
      socket.on('data', read).on('error', onError).on('end', lost).on('close', lost);
      socket.connect(at, '127.0.0.1');
      socket.write(`GET /serve/${port} HTTP/1.1\r\nHost: 127.0.0.1:${at}\r\nx-api-key: ${token}\r\nx-piecrust-owner: ${owner}\r\nConnection: Upgrade\r\nUpgrade: piecrust-serve\r\n\r\n`);
    }
    claim();
  }

  function accept(server, socket, rest) {
    if (server.maxConnections != null && server._connections >= server.maxConnections) {
      server.emit('drop', { localAddress: '127.0.0.1', remoteAddress: '127.0.0.1' });
      return socket.destroy();
    }
    socket.ref();
    socket._readableState.flowing = null; // as a fresh accepted socket: nothing is lost before a reader comes
    if (server.pauseOnConnect) socket.pause();
    if (rest.length) socket.unshift(rest);
    if (server.noDelay) socket.setNoDelay(true);
    if (server.keepAlive) socket.setKeepAlive(true, server.keepAliveInitialDelay * 1000);
    server._connections++;
    socket.server = socket._server = server; // net.Socket#_destroy counts down and lets close() finish
    server.emit('connection', socket);
  }
}
