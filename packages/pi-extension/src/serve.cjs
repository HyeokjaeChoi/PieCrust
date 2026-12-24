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
const cluster = require('node:cluster');
const { randomBytes, randomInt } = require('node:crypto');
const { errno } = require('node:os').constants;

// Connections that wait for clients at once. The proxy takes 8 for a port.
const POOL = 4;
// The proxy keeps a port for 1 s after clients took all that waited, also if its server died.
const KEPT = 1100;
let proxy;
try { proxy = new URL(process.env.HTTPS_PROXY || process.env.https_proxy); } catch {}
if (proxy?.hostname === '127.0.0.1' && proxy.password) install(Number(proxy.port), decodeURIComponent(proxy.password));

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
  } else if (typeof first === 'number' || (typeof first === 'string' && Number(first) >= 0)) {
    options = { port: first, host: typeof second === 'string' ? second : undefined };
  } else return null;
  const port = Number(options.port ?? 0);
  if (!Number.isInteger(port) || port < 0 || port > 65535) return null;
  return { port, host: options.host, signal: options.signal, callback };
}

// The ports in PIECRUST_LOOPBACK_PORTS are the policy's: they are open, and lead to the user's
// machine. TLS sockets are left alone: they connect through a plain one.
// 'connecting' stays true until the proxy has answered, so what is written meanwhile waits in Node.
function reach(at, token, mine) {
  const connect = net.Socket.prototype.connect;
  const direct = new Set([at, ...String(process.env.PIECRUST_LOOPBACK_PORTS ?? '').split(',').map(Number)]);
  const local = new Set(['localhost', '127.0.0.1', '::1', '0.0.0.0', '::']);
  const basic = `Basic ${Buffer.from(`piecrust:${token}`).toString('base64')}`;
  net.Socket.prototype.connect = function (...args) {
    const [options, callback] = Array.isArray(args[0]) ? args[0] : net._normalizeArgs(args);
    const port = Number(options.port), host = options.host || 'localhost';
    if (this.encrypted || options.path || !port || direct.has(port) || !local.has(host)) return connect.apply(this, args);
    const { emit, push } = this;
    let head = Buffer.alloc(0);
    const done = () => { this.emit = emit; this.push = push; };
    const refuse = (code) => {
      done();
      this.destroy(Object.assign(new Error(`connect ${code} ${host}:${port}`), { code, errno: -errno[code], syscall: 'connect', address: host, port }));
    };
    const go = () => {
      if (this.destroyed) return;
      this.emit = function (event, ...rest) {
        if (event === 'ready') return false;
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
    const wait = () => (mine.get(port)?._handle?.up === false ? setTimeout(wait, 2) : go());
    if (mine.get(port)?._handle?.up === false) { this.connecting = true; wait(); } else go();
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
    const waiting = new Set();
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
        for (const s of waiting) s.destroy();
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
      if (asked && !listening && performance.now() - started < KEPT) return void setTimeout(dial, 50);
      if (asked || listening) return fail('EADDRINUSE');
      handle.close();
      port = randomInt(49152, 65536);
      claim();
    }
    function claim() {
      if (server._handle !== handle) return;
      if (mine.has(port)) return asked ? void process.nextTick(fail, 'EADDRINUSE') : void ((port = randomInt(49152, 65536)), claim());
      mine.set(port, server);
      dial();
    }

    function dial() {
      if (server._handle !== handle) return;
      const socket = new net.Socket({ allowHalfOpen: server.allowHalfOpen });
      waiting.add(socket);
      if (!referenced && listening) socket.unref();
      let head = Buffer.alloc(0);
      let registered = false;
      let failure = 'ECONNRESET';
      const onError = (error) => { failure = error.code; };
      const lost = () => {
        if (!waiting.delete(socket)) return;
        socket.destroy();
        if (server._handle !== handle) return;
        if (!listening) return fail(errno[failure] ? failure : 'ECONNRESET');
        setTimeout(dial, 100).unref();
      };
      const drop = () => {
        waiting.delete(socket);
        socket.off('data', read).off('error', onError).off('end', lost).off('close', lost);
      };
      const refused = (status) => {
        drop();
        socket.on('error', () => {}).destroy();
        // 403: a port of the policy, or of a listener outside.
        if (status === 409 || (status === 403 && !asked && !listening && tries++ < 10)) return taken();
        // 503: a limit of the proxy. Those of a server that has just closed may still count.
        if (status === 503 && (listening || tries++ < 10)) return void setTimeout(dial, listening ? 100 : 20);
        fail(status === 503 ? 'ENOBUFS' : 'EACCES');
      };
      const read = (chunk) => {
        if (!registered) {
          head = Buffer.concat([head, chunk]);
          const end = head.indexOf('\r\n\r\n');
          if (end < 0) return;
          const status = Number(head.toString('latin1', 9, 12));
          if (status !== 101) return refused(status);
          registered = true;
          chunk = head.subarray(end + 4);
          if (!listening) {
            listening = handle.up = true;
            for (let i = 1; i < pool; i++) dial();
            server.emit('listening');
            if (!referenced) handle.unref();
          }
          if (!chunk.length || !waiting.has(socket)) return; // nobody yet, or closed by a 'listening' handler
        }
        if (chunk[0] !== 1) return void socket.destroy(); // not this protocol: 'close' dials again
        drop();
        dial();
        accept(server, socket, chunk.subarray(1));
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
