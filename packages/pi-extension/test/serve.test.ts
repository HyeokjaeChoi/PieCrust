// serve.cjs lets a Node server work in the macOS sandbox, where nothing may listen. Here real Node
// programs load it as they do there, and a small proxy stands for the session's (proxy/src/serve.rs).
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { EventEmitter, once } from "node:events";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer, type IncomingMessage } from "node:http";
import { connect, createServer as createTcp, type AddressInfo, type Socket } from "node:net";
import { constants, tmpdir } from "node:os";
import { join } from "node:path";
import { text } from "node:stream/consumers";
import { after, test, type TestContext } from "node:test";
import { createServer as createTls } from "node:tls";

const SERVE = new URL("../src/serve.cjs", import.meta.url).href;
// What a URL has to escape.
const TOKEN = "t@k:n";
const BASIC = `Basic ${Buffer.from(`piecrust:${TOKEN}`).toString("base64")}`;
const JOINED = Buffer.from([1]);
const OK = "HTTP/1.1 200 Connection Established\r\n\r\n";
// Only macOS loads the file. The helpers here need Unix.
const options = { timeout: 30_000, skip: process.platform === "win32" };

const folder = mkdtempSync(join(tmpdir(), "serve-"));
after(() => rmSync(folder, { recursive: true, force: true }));
// TLS without a key or a certificate anywhere.
const ANON = { ciphers: "ADH-AES256-GCM-SHA384@SECLEVEL=0", maxVersion: "TLSv1.2" } as const;

type Entry = { owner: string; idle: Socket[]; clients: Socket[] };

async function fakeProxy(t: TestContext) {
  const table = new Map<number, Entry>();
  const open = new Set<Socket>();
  const changed = new EventEmitter();
  const log: string[] = [];
  const answers: number[] = []; // for the next registrations, whatever their port
  const hang = new Set<number>(); // ports whose CONNECT is hung up on
  const hold = new Set<number>(); // ports whose CONNECT waits for release()
  const held: (() => void)[] = [];
  const split = new Set<number>(); // ports whose 101 comes in two parts
  const prompt = new Set<number>(); // if it names any, every other port is entered late
  // Ports where a client is there already: its bytes come in one write with the 101.
  const ahead = new Map<number, (inside: Socket) => void>();
  // Which side's first bytes go out in one write with what the proxy says before them.
  const together = new Map<number, "client" | "server">();

  const pipe = (inside: Socket, client: Socket) => void inside.pipe(client).pipe(inside);
  const carry = (inside: Socket, client: Socket, port: number) => {
    inside.removeAllListeners("end");
    if (together.get(port) === "client") {
      client.write(OK);
      client.once("data", (first: Buffer) => {
        inside.write(Buffer.concat([JOINED, first]));
        pipe(inside, client);
      });
    } else if (together.get(port) === "server") {
      client.write(OK.slice(0, 12)); // and the answer in two parts
      inside.write(JOINED);
      inside.once("data", (first: Buffer) => {
        inside.pause();
        setTimeout(() => {
          client.write(Buffer.concat([Buffer.from(OK.slice(12)), first]));
          pipe(inside, client);
        }, 20);
      });
    } else {
      client.write(OK);
      inside.write(JOINED);
      pipe(inside, client);
    }
  };

  const server = createServer((_request, response) => response.end("the proxy itself"));
  server.on("connection", (socket) => {
    open.add(socket);
    socket.on("close", () => open.delete(socket)).on("error", () => {});
  });
  const enter = (request: IncomingMessage, socket: Socket, port: number) => {
    const owner = String(request.headers["x-piecrust-owner"]);
    const good =
      request.url === `/serve/${port}` &&
      request.headers["x-api-key"] === TOKEN &&
      /^[0-9a-f]{32}$/.test(owner) &&
      request.headers.upgrade === "piecrust-serve" &&
      request.headers.host === `127.0.0.1:${at}`;
    const entry = table.get(port) ?? { owner, idle: [], clients: [] };
    const taken = entry.owner !== owner ? 409 : entry.idle.length >= 8 ? 503 : 101;
    const status = good ? (answers.shift() ?? taken) : 400;
    log.push(`${status} ${port}`);
    if (!status) return void socket.destroy();
    if (status !== 101) {
      return void socket.end(`HTTP/1.1 ${status} No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n`);
    }
    table.set(port, entry);
    const head = "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: piecrust-serve\r\n\r\n";
    const there = ahead.get(port);
    if (there) {
      ahead.delete(port);
      socket.write(`${head}\x01ahead`);
      return void there(socket);
    }
    if (split.has(port)) {
      socket.write(head.slice(0, 20));
      setTimeout(() => socket.write(head.slice(20)), 20);
    } else socket.write(head);
    socket.on("end", () => socket.destroy());
    socket.on("close", () => {
      const index = entry.idle.indexOf(socket);
      if (index < 0) return;
      entry.idle.splice(index, 1);
      if (!entry.idle.length && table.get(port) === entry) table.delete(port);
      changed.emit("change");
    });
    const client = entry.clients.shift();
    if (client) carry(socket, client, port);
    else entry.idle.push(socket);
    changed.emit("change");
  };
  server.on("upgrade", (request, stream) => {
    const port = Number(request.url?.slice("/serve/".length));
    if (!prompt.size || prompt.has(port)) return enter(request, stream as Socket, port);
    setTimeout(() => enter(request, stream as Socket, port), 50);
  });
  server.on("connect", (request, stream, head) => {
    const client = stream as Socket;
    const port = Number(request.url?.slice("localhost:".length));
    log.push(`CONNECT ${request.url}`);
    if (request.headers["proxy-authorization"] !== BASIC) return void client.end("HTTP/1.1 407 No\r\n\r\n");
    if (hang.has(port)) return void client.end();
    if (head.length) client.unshift(head);
    const go = () => {
      const entry = table.get(port);
      if (!entry) return void client.end("HTTP/1.1 502 No server\r\n\r\n");
      const inside = entry.idle.shift();
      if (inside) carry(inside, client, port);
      else entry.clients.push(client);
    };
    if (!hold.has(port)) return go();
    held.push(go);
    changed.emit("held");
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const at = (server.address() as AddressInfo).port;
  t.after(() => {
    for (const socket of open) socket.destroy();
    server.close();
  });

  return {
    url: `http://piecrust:${encodeURIComponent(TOKEN)}@127.0.0.1:${at}`,
    at,
    log,
    answers,
    hang,
    hold,
    together,
    split,
    prompt,
    ahead,
    held: () => once(changed, "held"),
    release: () => held.splice(0).forEach((go) => go()),
    async waiting(port: number, count: number) {
      while ((table.get(port)?.idle.length ?? 0) !== count) await once(changed, "change");
    },
    // Takes one that waits, as the user's browser does.
    visit(port: number, first = "", joined: Buffer = JOINED): Socket {
      const inside = table.get(port)?.idle.shift();
      assert.ok(inside, `nobody waits on ${port}`);
      inside.removeAllListeners("end");
      inside.write(Buffer.concat([joined, Buffer.from(first)]));
      return inside;
    },
  };
}

type Say = (message: unknown) => void;

// Runs `code` as a program of its own. Nothing of this file reaches it but the numbers.
function run(t: TestContext, url: string, code: (say: Say, ...numbers: number[]) => void, numbers: number[] = [], env = {}) {
  const cwd = mkdtempSync(join(folder, "p-"));
  const file = join(cwd, "program.cjs");
  writeFileSync(file, `(${code})(${["(message) => process.send(message)", ...numbers]});`);
  const child = spawn(process.execPath, [file], {
    cwd,
    env: { HTTPS_PROXY: url, http_proxy: url, no_proxy: "127.0.0.1", NODE_OPTIONS: `--import=${SERVE}`, ...env },
    stdio: ["ignore", "pipe", "pipe", "ipc"],
    detached: true, // to kill what it starts too
  });
  t.after(() => {
    try {
      process.kill(-child.pid!, "SIGKILL");
    } catch {
      // All of them have ended.
    }
  });
  let output = "";
  child.stdout!.on("data", (data) => (output += data));
  child.stderr!.on("data", (data) => (output += data));
  const messages: unknown[] = [];
  child.on("message", (message) => messages.push(message));
  const over = once(child, "close").then(([code]) => ({ code: code as number | null, output }));
  return {
    send: (message: string | number) => child.send(message),
    over,
    async next(): Promise<any> {
      while (!messages.length) {
        const ended = await Promise.race([once(child, "message").then(() => undefined), over]);
        if (ended && !messages.length) assert.fail(`the program ended with ${ended.code}: ${ended.output}`);
      }
      return messages.shift();
    },
  };
}

// Ports that nothing uses now, all different. They are below those of port 0 and of connect(), so no
// program comes to one of them by itself, and free on both addresses: a listener on one of them
// lets the other be bound, and takes what comes for its own.
async function freePorts(count: number): Promise<number[]> {
  const ports: number[] = [];
  for (let port = 20_000 + Math.floor(Math.random() * 20_000); ports.length < count; port++) {
    try {
      for (const host of ["127.0.0.1", "::"]) {
        const server = createTcp().listen(port, host);
        await once(server, "listening");
        server.close();
      }
      ports.push(port);
    } catch {
      // Taken.
    }
  }
  return ports;
}

const freePort = async () => (await freePorts(1))[0]!;
// The first of some numbers in a row. For ports where nothing really listens: the fake proxy's.
const freeRow = async () => (await freePort()) - 20;

// What a connection to a port of the real loopback gets.
function directly(port: number): Promise<string> {
  return text(connect(port, "127.0.0.1")).catch((error: NodeJS.ErrnoException) => error.code!);
}

function read(socket: Socket, length: number): Promise<string> {
  return new Promise((done, failed) => {
    let got = "";
    const more = (data: Buffer) => {
      got += data;
      if (got.length < length) return;
      socket.off("data", more).pause();
      done(got);
    };
    socket.on("data", more).resume();
    socket.once("close", () => failed(new Error(`closed after ${JSON.stringify(got)}`)));
  });
}

test("cp25_server_of_a_node_program_is_not_reached_or_loses_bytes", options, async (t) => {
  const proxy = await fakeProxy(t);
  const ports = await freePorts(7);
  const [web, thread, greets, late, paused, half, ahead] = ports as [number, number, number, number, number, number, number];
  proxy.together.set(web, "client");
  proxy.together.set(greets, "server");
  proxy.split.add(late);
  for (const port of ports) proxy.prompt.add(port); // the program's own server, below, is late
  const early = new Promise<Socket>((got) => proxy.ahead.set(ahead, got));
  // What listens on a socket that a server of Node has just accepted.
  const node = createTcp((c) => c.end(`${["data", "error", "end", "close"].map((name) => c.listenerCount(name))}`)).listen(0, "127.0.0.1");
  await once(node, "listening");
  t.after(() => node.close());
  const inNode = await directly((node.address() as AddressInfo).port);

  const server = run(
    t,
    proxy.url,
    (say, web, thread, greets, late, paused, half, ahead) => {
      const net = process.getBuiltinModule("node:net");
      const http = process.getBuiltinModule("node:http");
      const { Worker } = process.getBuiltinModule("node:worker_threads");
      const calls: [unknown, string][] = [];
      for (const name of ["setNoDelay", "setKeepAlive"] as const) {
        const real = net.Socket.prototype[name] as (...args: unknown[]) => any;
        net.Socket.prototype[name] = function (this: unknown, ...args: unknown[]) {
          if (args[0]) calls.push([this, `${name} ${args}`]);
          return real.apply(this, args);
        };
      }
      let ups = 0;
      const up = () => ++ups === 7 && say("up");
      http.createServer((request, response) => request.pipe(response)).listen(web, up);
      net.createServer((c) => c.end("hello")).listen(String(greets), up); // as from process.env.PORT
      net
        .createServer((c) => {
          // None of the file's is left: it would swallow an error, or pile up what comes.
          const has = ["data", "error", "end", "close"].map((name) => c.listenerCount(name));
          c.once("data", (data) => c.end(`got ${data}, listeners ${has}`));
        })
        .listen(ahead, up);
      for (const [at, pauseOnConnect] of [[late, false], [paused, true]] as const) {
        net
          .createServer({ pauseOnConnect }, (c) => {
            say(c.isPaused());
            process.once("message", () => {
              let got = "";
              c.on("data", (data) => (got += data)).on("end", () => say(got));
              c.resume();
            });
          })
          .listen(at, up);
      }
      net
        .createServer({ allowHalfOpen: true, noDelay: true, keepAlive: true, keepAliveInitialDelay: 5000 }, (c) => {
          let got = "";
          const its = () => calls.filter(([socket]) => socket === c).map(([, call]) => call);
          // Half open: it may still answer later, not only at once.
          c.on("data", (data) => (got += data)).on("end", () => setImmediate(() => c.end(`after the end of ${got}: ${its()}`)));
        })
        .listen(half, up);
      const source = `import net from "node:net"; import { parentPort } from "node:worker_threads";
        net.createServer((c) => c.end("from a thread")).listen(${thread}, () => parentPort.postMessage("up"));`;
      new Worker(new URL(`data:text/javascript,${encodeURIComponent(source)}`)).once("message", up);

      // A server of the program itself, before the proxy knows of it. The socket that asks for it
      // is given up twice, and the third time it arrives.
      let accepted = 0;
      const own = net.createServer((c) => {
        accepted++;
        c.end("own");
      });
      own.listen({ port: undefined, host: "localhost" });
      const address = own.address() as { address: string; family: string; port: number };
      const again = new net.Socket();
      let closes = 0;
      let answer = "";
      let connecting = false;
      again.on("data", (data) => (answer += data));
      again.on("close", () => {
        if (++closes === 3) {
          say([address.address, address.family, answer, accepted, connecting]);
          return void own.close();
        }
        again.connect(address.port);
        if (closes === 1) again.destroy();
        else connecting = again.connecting;
      });
      again.connect(address.port).destroy();
    },
    [web, thread, greets, late, paused, half, ahead],
  );
  const first = [await server.next(), await server.next()];
  assert.deepEqual(first.sort(), [["::1", "IPv6", "own", 1, true], "up"]);
  assert.equal(await text(await early), `got ahead, listeners ${inNode}`);
  for (const at of [web, greets, late, paused, half, ahead]) await proxy.waiting(at, 4);
  assert.equal(await directly(web), "ECONNREFUSED", "nothing listens outside");
  // The proxy ends one that waits: the program closes its side too, and one takes its place.
  const dropped = proxy.visit(half, "", Buffer.alloc(0));
  dropped.end();
  assert.equal(await text(dropped), "");
  await proxy.waiting(half, 4);

  const client = run(
    t,
    proxy.url,
    (say, web, thread, greets) => {
      const net = process.getBuiltinModule("node:net");
      const http = process.getBuiltinModule("node:http");
      const body = process.getBuiltinModule("node:crypto").randomBytes(3 << 20);
      const post = (host: string, agent: InstanceType<typeof http.Agent> | false) =>
        new Promise<boolean>((done, failed) => {
          const request = http.request({ host, port: web, method: "POST", agent }, (response) => {
            const got: Buffer[] = [];
            response.on("data", (data) => got.push(data)).on("end", () => done(Buffer.concat(got).equals(body)));
          });
          request.on("error", failed).end(body);
        });
      const all = (at: number) =>
        new Promise<string>((done) => {
          let got = "";
          net.connect(at, "127.0.0.1").on("data", (data) => (got += data)).on("end", () => done(got));
        });
      const events = () =>
        new Promise<string[]>((done) => {
          const seen: string[] = [];
          const socket = net.connect({ port: web, host: "localhost" }, () => seen.push("callback"));
          for (const name of ["connect", "ready"]) socket.on(name, () => seen.push(name));
          socket.on("data", () => socket.destroy()).on("close", () => done(seen));
          socket.write("GET / HTTP/1.1\r\nHost: localhost\r\n\r\n");
        });
      (async () => {
        const kept = new http.Agent({ keepAlive: true, maxSockets: 1 });
        const hosts = [];
        for (const host of ["localhost", "127.0.0.1", "::1"]) hosts.push(await post(host, false));
        const twice = [await post("localhost", kept), await post("localhost", kept)];
        kept.destroy();
        const fetched = await fetch(`http://localhost:${web}/`, { method: "POST", body });
        const same = Buffer.from(await fetched.arrayBuffer()).equals(body);
        say({ hosts, twice, same, greeting: await all(greets), thread: await all(thread), events: await events() });
        process.exit();
      })();
    },
    [web, thread, greets],
  );
  assert.deepEqual(await client.next(), {
    hosts: [true, true, true],
    twice: [true, true],
    same: true,
    greeting: "hello",
    thread: "from a thread",
    events: ["callback", "connect", "ready"],
  });
  assert.deepEqual(await client.over, { code: 0, output: "" });

  // Bytes that are there before anybody reads, the first of them in one write with the 0x01.
  for (const [at, pauses] of [[late, false], [paused, true]] as const) {
    const visitor = proxy.visit(at, "early ");
    assert.equal(await server.next(), pauses, "pauseOnConnect");
    visitor.end("later");
    server.send("read");
    assert.equal(await server.next(), "early later");
  }
  assert.equal(proxy.log.filter((line) => line === `101 ${half}`).length, 5, "4, and 1 for the one that ended");
  const visitor = proxy.visit(half, "x");
  visitor.end();
  assert.equal(await text(visitor), "after the end of x: setNoDelay true,setKeepAlive true,5000");
});

test("cp25_node_program_gets_another_server_than_its_own", options, async (t) => {
  const proxy = await fakeProxy(t);
  const port = await freeRow();
  const asks = (say: Say, start: number) => {
    const net = process.getBuiltinModule("node:net");
    const listen = (port: number, server = net.createServer((c) => c.end("here"))) => {
      server.removeAllListeners("error").removeAllListeners("listening");
      server.on("error", (error: NodeJS.ErrnoException & { port?: number; address?: string }) => {
        const { code, errno, syscall, address, port, message } = error;
        say({ code, errno, syscall, address, port, message, listening: server.listening });
        // The same server again, as a program that looks for a free port does.
        if (start && port === start && code === "EADDRINUSE") listen(start + 1, server);
      });
      server.listen(port, () => say({ port: (server.address() as { port: number }).port }));
    };
    process.on("message", (port: number) => {
      if (port >= 0) return listen(port);
      // Closed before it hears that the port is taken: it must not hear it then.
      net.createServer().on("error", () => say("an error")).listen(-port).close();
      setImmediate(() => say("quiet"));
    });
    if (start) listen(start);
  };
  const refused = (code: "EADDRINUSE" | "EACCES" | "ENOBUFS" | "ECONNRESET", port: number) => ({
    code,
    errno: -constants.errno[code],
    syscall: "listen",
    address: "::",
    port,
    message: `listen ${code}: ${code === "EADDRINUSE" ? "address already in use" : "proxy refused"} :::${port}`,
    listening: false,
  });

  // Its picks for a port 0, the first one twice: chance repeats one, and that is no fault.
  const again = port - 100;
  const picks = join(folder, "picks.cjs");
  writeFileSync(
    picks,
    `const ports = [${again}, ${again}]; let next = ${again - 1}; require("node:crypto").randomInt = (from) => (from === 49152 ? ports.shift() ?? next-- : 1);`,
  );
  const one = run(t, proxy.url, asks, [0], { NODE_OPTIONS: `--require=${picks} --import=${SERVE}` });
  one.send(port);
  assert.deepEqual(await one.next(), { port });
  await proxy.waiting(port, 4);
  // The same program again, twice, and another one.
  for (let i = 0; i < 2; i++) {
    one.send(port);
    assert.deepEqual(await one.next(), refused("EADDRINUSE", port));
  }
  one.send(-port);
  assert.equal(await one.next(), "quiet");
  const other = run(t, proxy.url, asks, [port]);
  assert.deepEqual(await other.next(), refused("EADDRINUSE", port));
  assert.deepEqual(await other.next(), { port: port + 1 });
  await proxy.waiting(port + 1, 4);
  // One that a program starts gets its environment, but not its ports.
  const parent = run(
    t,
    proxy.url,
    (say, port) => {
      const source = `require("node:net").createServer()
        .on("error", (error) => { process.stdout.write(error.code); process.exit(); })
        .listen(${port}, () => { process.stdout.write("shares the port"); process.exit(); });`;
      const net = process.getBuiltinModule("node:net");
      net.createServer().listen(port, () => {
        const child = process.getBuiltinModule("node:child_process").spawn(process.execPath, ["-e", source]);
        let got = "";
        child.stdout.on("data", (data) => (got += data)).on("end", () => say(got));
      });
    },
    [port + 2],
  );
  assert.equal(await parent.next(), "EADDRINUSE");
  // Port 0 that comes to a port which the program serves takes another one.
  const rigged = join(folder, "rigged.cjs");
  // They are picked where Node picks a port 0 on macOS, from 49152 on.
  writeFileSync(
    rigged,
    `const ports = [${port + 5}, ${port + 6}]; require("node:crypto").randomInt = (from, to) => (from === 49152 && to === 65536 ? ports.shift() : 1);`,
  );
  const twice = run(
    t,
    proxy.url,
    (say, port) => {
      const net = process.getBuiltinModule("node:net");
      net.createServer().listen(port, () => {
        const other = net.createServer().listen(0, () => say((other.address() as { port: number }).port - port));
      });
    },
    [port + 5],
    { NODE_OPTIONS: `--require=${rigged} --import=${SERVE}` },
  );
  assert.equal(await twice.next(), 1);
  // Nothing dials any more before the proxy's answers are written down below, for whoever comes next.
  for (const at of [port + 2, port + 5, port + 6]) await proxy.waiting(at, 4);

  // What the proxy may answer, in turn. 0 stands for "any port".
  const ask = async (wished: number, ...answers: number[]) => {
    proxy.log.length = 0;
    proxy.answers.push(...answers);
    one.send(wished);
    const got = await one.next();
    assert.deepEqual(proxy.answers, []);
    if (got.code === undefined) await proxy.waiting(got.port, 4);
    return got;
  };
  const times = (count: number, status: number) => Array<number>(count).fill(status);
  // Its own port, still kept: a program that is started again at once.
  assert.deepEqual(await ask(port + 3, 409, 409, 409), { port: port + 3 });
  // Port 0 takes another one, ten times at most.
  const moved = await ask(0, 403, 409);
  assert.ok(moved.port > 0);
  // Each refusal leads to another try. Three lines of those, then one for each connection that waits.
  assert.equal(proxy.log.length, 6, proxy.log.join(", "));
  assert.deepEqual(proxy.log.slice(0, 3), [`403 ${again}`, `409 ${again}`, `101 ${moved.port}`]);
  // What it gave up is not its own any more.
  assert.deepEqual(await ask(again), { port: again });
  const tenth = await ask(0, ...times(10, 403));
  assert.ok(tenth.port > 0);
  // Listening, neither moves, though no port was asked for: what takes a connection's place is refused.
  for (const [server, status, code] of [[tenth, 409, "EADDRINUSE"], [moved, 403, "EACCES"]] as const) {
    proxy.answers.push(status);
    assert.equal(await text(proxy.visit(server.port)), "here");
    assert.deepEqual(await one.next(), refused(code, server.port));
  }
  assert.equal((await ask(0, ...times(11, 403))).code, "EACCES");
  assert.deepEqual(await ask(port + 4, 403), refused("EACCES", port + 4));
  assert.deepEqual(await ask(port + 4, 400), refused("EACCES", port + 4));
  // Hung up on without an answer.
  assert.deepEqual(await ask(port + 4, 0), refused("ECONNRESET", port + 4));
  assert.deepEqual(await ask(port + 4, ...times(11, 503)), refused("ENOBUFS", port + 4));
  assert.deepEqual(await ask(port + 4, ...times(10, 503)), { port: port + 4 });

  // While it listens: what takes a connection's place is refused, lost or not of this protocol.
  const at = port + 4;
  proxy.answers.push(503, 503);
  assert.equal(await text(proxy.visit(at)), "here");
  await proxy.waiting(at, 4);
  proxy.visit(at, "", Buffer.alloc(0)).destroy();
  await proxy.waiting(at, 4);
  const stray = proxy.visit(at, "", Buffer.from([2]));
  assert.equal(await text(stray), "", "no client came with it");
  await proxy.waiting(at, 4);
  proxy.answers.push(409);
  const last = proxy.visit(at);
  assert.deepEqual(await one.next(), refused("EADDRINUSE", at));
  assert.equal(await text(last), "here");
});

test("cp25_connection_of_a_node_program_goes_astray", options, async (t) => {
  const proxy = await fakeProxy(t);
  const real = async (words: string, secure = false) => {
    // A client that has seen enough may reset the connection.
    const say = (c: Socket) => void c.on("error", () => {}).end(words);
    const server = secure ? createTls({ ...ANON, dhparam: "auto" }, say) : createTcp(say);
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    t.after(() => server.close());
    return (server.address() as AddressInfo).port;
  };
  const listed = [await real("listed"), await real("listed, TLS", true)] as const;
  const unlisted = [await real("unlisted"), await real("unlisted, TLS", true)] as const;
  const [nobody, hung, own] = (await freePorts(3)) as [number, number, number];
  proxy.hang.add(hung);
  proxy.hold.add(own);

  const client = run(
    t,
    proxy.url,
    (say, listed, listedTls, unlisted, unlistedTls, nobody, hung, own, at) => {
      const net = process.getBuiltinModule("node:net");
      const tls = process.getBuiltinModule("node:tls");
      const secure = {
        ciphers: "ADH-AES256-GCM-SHA384@SECLEVEL=0",
        maxVersion: "TLSv1.2",
        rejectUnauthorized: false,
        checkServerIdentity: () => undefined,
      } as const;
      const all = (socket: ReturnType<typeof net.connect>) =>
        new Promise<unknown>((done) => {
          let got = "";
          socket.on("data", (data) => (got += data)).on("end", () => done(got));
          socket.on("error", (error: NodeJS.ErrnoException & { address?: string; port?: number }) => {
            const { code, errno, syscall, address, port, message } = error;
            done({ code, errno, syscall, address, port, message });
          });
        });
      // With 'onread' the program takes what arrives itself, so the proxy is not asked.
      const onread = (port: number, connect: (options: any) => ReturnType<typeof net.connect>) =>
        new Promise<unknown>((done) => {
          const callback = (length: number, buffer: Uint8Array) => {
            done(Buffer.from(buffer).toString("latin1", 0, length));
            socket.destroy();
            return true;
          };
          const socket = connect({ ...secure, port, onread: { buffer: Buffer.alloc(64), callback } });
          socket.on("error", (error: NodeJS.ErrnoException) => done(error.code));
        });
      (async () => {
        const lookup = (_host: string, _options: unknown, done: (error: null, address: string, family: number) => void) =>
          done(null, "127.0.0.1", 4);
        const unix = net.createServer((c) => c.end("unix")).listen("socket");
        let peer: unknown;
        const listedSecure = tls.connect({ ...secure, port: listedTls }, () => (peer = listedSecure.remoteAddress));
        const direct = [
          await all(net.connect(listed, "localhost")),
          await all(listedSecure),
          // A name of another computer, which here leads to this one.
          await all(net.connect({ host: "elsewhere.test", port: unlisted, lookup, autoSelectFamily: false })),
          await all(net.connect({ path: "socket", port: nobody })), // the path counts, not the port
          await (await fetch(`http://127.0.0.1:${at}/`)).text(),
          await onread(unlisted, net.connect),
          await onread(unlistedTls, tls.connect),
          // A TLS socket that the program connects itself would read the proxy's answer too.
          await new Promise((done) => {
            const bare = new tls.TLSSocket(undefined as never);
            bare.on("error", (error: NodeJS.ErrnoException) => done(error.code));
            bare.connect(unlisted, () => {
              bare.destroy();
              done("connected");
            });
          }),
        ];
        unix.close();
        const errors: unknown[] = [];
        for (const host of ["localhost", "127.0.0.1", "::1", "0.0.0.0", "::"]) {
          errors.push(await all(net.connect({ port: nobody, host })));
        }
        errors.push(await all(new net.Socket().connect(hung)));
        errors.push(await all(net.connect(65535))); // the highest port is one too
        net.connect(0).on("error", () => {}); // and 0 is none: Node's own
        // Gone before the answer.
        net.connect(nobody).destroy();

        net.createServer((c) => c.pipe(c)).listen(own, () => {
          // Given up while the proxy has not answered, and used again.
          const socket = net.connect(own, "localhost");
          process.once("message", () => {
            socket.destroy();
            socket.once("close", () => {
              socket.connect(own, "localhost");
              process.once("message", () => {
                socket.end("held");
                say(socket.connecting);
              });
              all(socket).then((echo) => say({ direct, peer, errors, echo }));
            });
          });
        });
      })();
    },
    [...listed, ...unlisted, nobody, hung, own, proxy.at],
    { PIECRUST_LOOPBACK_PORTS: `1,${listed}` },
  );
  await proxy.held();
  client.send("give up");
  await proxy.held();
  client.send("write");
  assert.equal(await client.next(), true, "connecting, until the proxy has answered");
  await proxy.waiting(own, 4);
  proxy.release();
  const failed = (code: "ECONNREFUSED" | "ECONNRESET", address: string, port: number) => ({
    code,
    errno: -constants.errno[code],
    syscall: "connect",
    address,
    port,
    message: `connect ${code} ${address}:${port}`,
  });
  assert.deepEqual(await client.next(), {
    direct: ["listed", "listed, TLS", "unlisted", "unix", "the proxy itself", "unlisted", "unlisted, TLS", "connected"],
    peer: "127.0.0.1", // as Node's own TLS socket tells it
    errors: [
      ...["localhost", "127.0.0.1", "::1", "0.0.0.0", "::"].map((host) => failed("ECONNREFUSED", host, nobody)),
      failed("ECONNRESET", "localhost", hung),
      failed("ECONNREFUSED", "localhost", 65535),
    ],
    echo: "held",
  });
  // All that came to the proxy with CONNECT: nothing of what goes directly.
  const asked = new Set(proxy.log.filter((line) => line.startsWith("CONNECT")));
  assert.deepEqual(
    [...asked],
    [nobody, hung, 65535, own].map((port) => `CONNECT localhost:${port}`),
  );
  const named = proxy.log.filter((line) => line === `CONNECT localhost:${nobody}`);
  assert.equal(named.length, 5, "each name of loopback asks the proxy");
});

test("cp25_node_program_with_a_server_ends_too_early_or_never", options, async (t) => {
  const proxy = await fakeProxy(t);
  const port = await freeRow();
  // Each of these ends by itself, and says nothing.
  const ends: Array<(say: Say, port: number) => void> = [
    (_say, port) => {
      const server = process.getBuiltinModule("node:net").createServer();
      server.listen(port, () => server.close(() => server.listen(port, () => server.close())));
    },
    (_say, port) => {
      // Unreferenced before it listens: what waits for it still runs.
      const server = process.getBuiltinModule("node:net").createServer();
      server.unref().listen(port, () => process.stdout.write("listening"));
    },
    (_say, port) => {
      const server = process.getBuiltinModule("node:net").createServer();
      server.listen(port, () => server.unref());
    },
    (_say, port) => {
      const net = process.getBuiltinModule("node:net");
      net.createServer().listen({ port, signal: AbortSignal.abort() });
      const stop = new AbortController();
      net.createServer().listen({ port: port + 1, signal: stop.signal }, () => stop.abort());
    },
    (_say, port) => {
      // Closed by what waits for 'listening', although a client is there already.
      const server = process.getBuiltinModule("node:net").createServer(() => process.stdout.write("accepted"));
      server.listen(port, () => server.close());
    },
    (_say, port) => {
      // Unreferenced before the proxy has answered: 'listening' still comes.
      const server = process.getBuiltinModule("node:net").createServer();
      server.listen(port, () => process.stdout.write("listening")).unref();
    },
  ];
  const early = new Promise<Socket>((got) => proxy.ahead.set(port + 8, got));
  const ended = ends.map((code, index) => run(t, proxy.url, code, [port + 2 * index]).over);
  assert.deepEqual(await Promise.all(ended), [
    { code: 0, output: "" },
    { code: 0, output: "listening" },
    { code: 0, output: "" },
    { code: 0, output: "" },
    { code: 0, output: "" },
    { code: 0, output: "listening" },
  ]);
  assert.equal(await text(await early), "", "no connection");

  // Closed while it waits to ask again: it asks no more. The program's only timer is that one.
  const retried = port + 17;
  proxy.answers.push(409);
  const given = run(t, proxy.url, (_say, port) => {
    const server = process.getBuiltinModule("node:net").createServer().on("listening", () => process.stdout.write("listening"));
    const later = setTimeout;
    globalThis.setTimeout = ((wake: () => void, ms: number) => (process.nextTick(() => server.close()), later(wake, ms))) as typeof setTimeout;
    server.listen(port);
  }, [retried]);
  assert.deepEqual(await given.over, { code: 0, output: "" });
  assert.deepEqual(proxy.log.filter((line) => line.endsWith(` ${retried}`)), [`409 ${retried}`]);

  // ref() after unref() holds the program, and an open connection does so without the server.
  const [held, open, closing, full] = [port + 12, port + 13, port + 14, port + 15];
  const referenced = run(t, proxy.url, (say, port) => {
    let served = 0;
    // More than wait at once, so that the later ones are dialled after the ref().
    const server = process.getBuiltinModule("node:net").createServer((c) => c.end("here", () => ++served === 6 && server.close()));
    server.listen(port, () => say(server.unref().ref().listening));
  }, [held]);
  assert.equal(await referenced.next(), true);
  for (let i = 0; i < 6; i++) {
    await proxy.waiting(held, 4);
    const visitor = proxy.visit(held);
    assert.equal(await text(visitor), "here");
    visitor.end(); // as a browser does: the program waits for that, as in Node
  }
  assert.deepEqual(await referenced.over, { code: 0, output: "" });

  const connected = run(t, proxy.url, (say, port) => {
    const net = process.getBuiltinModule("node:net");
    process.on("message", () => {});
    const server = net.createServer((c) => {
      process.removeAllListeners("message"); // only the connection holds the program now
      c.pipe(c);
    });
    server.listen(port, () => say(server.unref().listening));
  }, [open]);
  await connected.next();
  await proxy.waiting(open, 4);
  const talk = proxy.visit(open, "one");
  assert.equal(await read(talk, 3), "one");
  talk.write("two");
  assert.equal(await read(talk, 3), "two");
  talk.end();
  assert.deepEqual(await connected.over, { code: 0, output: "" });

  const closes = run(t, proxy.url, (say, port) => {
    const net = process.getBuiltinModule("node:net");
    let closed = false;
    const server = net.createServer((c) => {
      server.close(() => {
        closed = true;
        say("closed");
      });
      server.getConnections((_error, count) => c.once("data", () => c.end(`${closed} ${count} ${server.address()}`)));
    });
    server.listen(port, () => say("up"));
  }, [closing]);
  await closes.next();
  await proxy.waiting(closing, 4);
  const stays = proxy.visit(closing);
  await proxy.waiting(closing, 0); // close() takes what waits
  stays.write("?");
  assert.equal(await text(stays), "false 1 null");
  stays.end();
  assert.equal(await closes.next(), "closed");
  assert.deepEqual(await closes.over, { code: 0, output: "" });

  const limited = run(t, proxy.url, (say, port) => {
    const server = process.getBuiltinModule("node:net").createServer((c) => {
      c.on("close", () => say("free")).pipe(c);
    });
    server.maxConnections = 1;
    server.on("drop", say).listen(port, () => say("up"));
  }, [full]);
  await limited.next();
  await proxy.waiting(full, 4);
  const first = proxy.visit(full, "one");
  assert.equal(await read(first, 3), "one");
  assert.equal(await text(proxy.visit(full, "two")), "", "one too many is closed");
  assert.deepEqual(await limited.next(), { localAddress: "127.0.0.1", remoteAddress: "127.0.0.1" });
  first.end();
  assert.equal(await limited.next(), "free");
  await proxy.waiting(full, 4);
  assert.equal(await read(proxy.visit(full, "three"), 5), "three");

  // The workers of a cluster share a port, with one waiting connection each. One that is let go
  // takes no more, and ends when its last client leaves.
  const both = port + 16;
  const cluster = run(t, proxy.url, (say, port) => {
    const cluster = process.getBuiltinModule("node:cluster");
    if (cluster.isPrimary) {
      let up = 0;
      for (let i = 0; i < 2; i++) cluster.fork().on("message", (message) => say([message, ++up]));
      process.once("message", () => cluster.disconnect());
    } else {
      const net = process.getBuiltinModule("node:net");
      // The file gets its connections with connect(), and has asked for all of them when it listens.
      const connect = net.Socket.prototype.connect as (...args: unknown[]) => any;
      let asked = 0;
      net.Socket.prototype.connect = function (this: unknown, ...args: unknown[]) {
        asked++;
        return connect.apply(this, args);
      };
      const server = net.createServer((c) => {
        c.write("from a worker: ");
        c.pipe(c);
      });
      server.on("error", (error: NodeJS.ErrnoException) => process.send!(error.code));
      server.listen(port, () => process.send!(`listening, ${asked} waiting`));
    }
  }, [both]);
  assert.deepEqual([await cluster.next(), await cluster.next()], [["listening, 1 waiting", 1], ["listening, 1 waiting", 2]]);
  await proxy.waiting(both, 2);
  const kept = proxy.visit(both);
  assert.equal(await read(kept, 15), "from a worker: ");
  cluster.send("end");
  await proxy.waiting(both, 0);
  kept.write("still");
  assert.equal(await read(kept, 5), "still");
  kept.end();
  assert.deepEqual(await cluster.over, { code: 0, output: "" });

  // One server and nothing else. The proxy ends all that waits at once: it lives on. Told to, it
  // unref()s, and what tells it does not hold it.
  const lonely = (say: Say, port: number) => {
    const server = process.getBuiltinModule("node:net").createServer((c) => c.end("still here"));
    server.listen(port, () => say("up"));
    process.on("message", () => server.unref());
    process.channel!.unref();
  };
  const drop = (at: number) => {
    for (let i = 0; i < 4; i++) proxy.visit(at, "", Buffer.alloc(0)).end();
  };
  const again = run(t, proxy.url, lonely, [port + 3]);
  await again.next();
  await proxy.waiting(port + 3, 4);
  drop(port + 3);
  assert.equal(await Promise.race([proxy.waiting(port + 3, 4), again.over]), undefined, "the program ended");
  const visitor = proxy.visit(port + 3);
  assert.equal(await text(visitor), "still here");
  visitor.end();
  again.send("unref");
  assert.deepEqual(await again.over, { code: 0, output: "" });

  // Unreferenced, no timer for a next dial holds it: not after a drop, nor after a 503.
  const loose = run(t, proxy.url, (say, port) => {
    const holds: boolean[] = [];
    const later = setTimeout;
    globalThis.setTimeout = ((wake: () => void, ms: number) => {
      const timer = later(wake, ms);
      process.nextTick(() => holds.push(timer.hasRef()));
      return timer;
    }) as typeof setTimeout;
    const server = process.getBuiltinModule("node:net").createServer();
    server.listen(port, () => say(server.unref().listening));
    process.once("message", () => say(holds)); // holds it until then
  }, [port + 19]);
  await loose.next();
  await proxy.waiting(port + 19, 4);
  proxy.answers.push(503, 503, 503, 503);
  drop(port + 19);
  await proxy.waiting(port + 19, 4);
  loose.send("say");
  assert.deepEqual(await loose.next(), Array(8).fill(false));
  assert.deepEqual(await loose.over, { code: 0, output: "" });

  // ref() when only the next dials are left: it lives on. Those that have dialled are let go of.
  const back = run(t, proxy.url, (say, port) => {
    const timers: { ref(): unknown }[] = [];
    const later = setTimeout;
    const held = setInterval(() => {}, 1000); // holds it until it ref()s again
    const server = process.getBuiltinModule("node:net").createServer((c) => {
      let old = 0;
      for (const timer of timers) timer.ref = () => old++;
      server.ref();
      c.end(`still here, ${old} old timers`);
    });
    globalThis.setTimeout = ((wake: () => void, ms: number) => {
      const timer = later(wake, ms);
      // The fourth: all that waited are gone. Then ref() of the server is all that holds it.
      if (timers.push(timer) === 4) process.nextTick(() => (server.ref(), clearInterval(held)));
      return timer;
    }) as typeof setTimeout;
    server.listen(port, () => say(server.unref().listening));
  }, [port + 11]);
  await back.next();
  await proxy.waiting(port + 11, 4);
  drop(port + 11);
  assert.equal(await Promise.race([proxy.waiting(port + 11, 4), back.over]), undefined, "the program ended");
  assert.equal(await text(proxy.visit(port + 11)), "still here, 0 old timers");

  // Unreferenced, it ends also while the proxy is gone (it hangs up on each new one), or says 503
  // again and again.
  for (const [status, at] of [[0, port + 5], [503, port + 7]] as const) {
    const refused = run(t, proxy.url, lonely, [at]);
    await refused.next();
    await proxy.waiting(at, 4);
    proxy.answers.push(...Array<number>(10_000).fill(status));
    drop(at);
    const redials = () => proxy.log.filter((line) => line === `${status} ${at}`).length;
    // Two rounds of them, unless it gives up.
    let over: unknown;
    for (let i = 0; i < 500 && !over && redials() < 8; i++) over = await Promise.race([refused.over, new Promise<void>((next) => setTimeout(next, 10))]);
    assert.ok(!over && redials() >= 8, `gave up after ${redials()} redials`);
    refused.send("unref");
    assert.deepEqual(await refused.over, { code: 0, output: "" });
    proxy.answers.length = 0;
  }

  // A worker that is let go before it listens has no primary to tell: its channel is closed.
  const leaving = run(t, proxy.url, (_say, port) => {
    const cluster = process.getBuiltinModule("node:cluster");
    if (cluster.isPrimary) return void cluster.fork();
    process.once("disconnect", () => {
      const server = process.getBuiltinModule("node:net").createServer();
      server.listen(port, () => server.close(() => process.stdout.write("listened")));
    });
    cluster.worker!.disconnect(); // process.disconnect(), as one that leaves of its own
  }, [port + 9]);
  assert.deepEqual(await leaving.over, { code: 0, output: "listened" });
});

test("cp25_node_program_behaves_differently_with_the_file_loaded", options, async (t) => {
  const proxy = await fakeProxy(t);
  const serves = (say: Say) => {
    const server = process.getBuiltinModule("node:net").createServer((c) => c.end("real", () => server.close()));
    // Not on all addresses: port 0 there can be one that another program holds on 127.0.0.1.
    server.listen(0, "127.0.0.1", () => say((server.address() as { port: number }).port));
  };
  // Without the session's proxy in the environment, listen() is Node's own.
  const at = `127.0.0.1:${proxy.at}`;
  for (const value of ["", "not an address", `http://piecrust:x@localhost:${proxy.at}`, `http://${at}`]) {
    const program = run(t, value, serves);
    assert.equal(await directly(await program.next()), "real", value);
    assert.deepEqual(await program.over, { code: 0, output: "" }, value);
  }
  // Only the name in small letters.
  const small = run(t, "", serves, [], { https_proxy: proxy.url });
  const held = await small.next();
  await proxy.waiting(held, 4); // served, not asked directly: any program may listen on a random port

  // A proxy that is not there.
  const gone = `http://piecrust:x@127.0.0.1:${await freePort()}`;
  const quiet = run(t, gone, () => void process.stdout.write("done"));
  assert.deepEqual(await quiet.over, { code: 0, output: "done" });
  const without = run(t, gone, (say) => {
    const net = process.getBuiltinModule("node:net");
    net
      .createServer()
      .on("error", (error: NodeJS.ErrnoException) => {
        net.connect(1234).on("error", (other: NodeJS.ErrnoException) => say([error.code, error.message, other.code]));
      })
      .listen(1234);
  });
  assert.deepEqual(await without.next(), ["ECONNREFUSED", "listen ECONNREFUSED: proxy refused :::1234", "ECONNREFUSED"]);
  assert.deepEqual(await without.over, { code: 0, output: "" });

  // Calls of listen() and connect() give what they give in Node without the file.
  const forms = (say: Say) => {
    const net = process.getBuiltinModule("node:net");
    const listens = (...args: unknown[]) =>
      new Promise<unknown>((done) => {
        const server = net.createServer();
        const events: unknown[] = [];
        const close = () => {
          events.push(server.listening);
          server.close(() => done([...events, server.address(), server.listening]));
        };
        server.on("error", (error: NodeJS.ErrnoException) => done([error.code]));
        server.on("listening", () => {
          const address = server.address() as string | { address: string; family: string; port: number };
          events.push(typeof address === "string" ? address : [address.address, address.family, address.port > 0]);
          try {
            server.listen(0);
          } catch (error) {
            events.push((error as NodeJS.ErrnoException).code);
          }
          setImmediate(close);
        });
        try {
          const listen = server.listen as (...args: unknown[]) => unknown;
          const given = args.map((arg) => (arg === "callback" ? () => events.push("callback") : arg));
          events.push(listen.apply(server, given) === server);
        } catch (error) {
          done([(error as NodeJS.ErrnoException).code]);
        }
      });
    const fails = (port: unknown) => {
      try {
        net.connect(port as number).on("error", () => {});
        return "no error";
      } catch (error) {
        return (error as NodeJS.ErrnoException).code;
      }
    };
    (async () => {
      const got: unknown[] = [];
      for (const args of [
        [],
        ["callback"],
        [null, "callback"],
        [0, "callback"],
        ["0", "callback"],
        [0, "0.0.0.0", "callback"],
        [0, "::1", 511, "callback"],
        [0, 511, "callback"],
        [{ port: 0, host: "127.0.0.1" }, "callback"],
        [{ port: undefined }, "callback"],
        [-1],
        [65536],
        [1.5],
        [{ port: "x" }],
        [{}],
        [true],
        [""],
        [" "],
        [{ port: true }],
        [{ fd: 1000, port: 0 }], // the handle counts, not the port
        [{ _handle: {}, port: 0 }],
        [{ port: null }],
        [{ path: "a path" }, "callback"],
        ["a socket", "callback"],
      ]) {
        got.push([JSON.stringify(args), await listens(...args)]);
      }
      net.createServer().close((error?: NodeJS.ErrnoException) => {
        // The last: what else connect() is told goes with it.
        const none = [{ port: -1 }, { port: 65536 }, { port: "x" }, { port: "" }, { port: true }, { port: "1.5" }];
        const ports = [-1, 65536, ...none, { port: 1, localAddress: "x" }];
        say([...got, error?.code, ...ports.map(fails)]);
      });
    })();
  };
  const plain = run(t, proxy.url, forms, [], { NODE_OPTIONS: "" });
  const loaded = run(t, proxy.url, forms);
  assert.deepEqual(await loaded.next(), await plain.next());
  assert.deepEqual(await loaded.over, { code: 0, output: "" });

  // And a cluster tells its primary what it tells in Node, and ends when it is let go.
  const clustered = (say: Say, ...ports: number[]) => {
    const cluster = process.getBuiltinModule("node:cluster");
    const hosts = ["", "127.0.0.1", "::1"];
    if (cluster.isPrimary) {
      const heard: unknown[] = [];
      let left = hosts.length;
      cluster.on("listening", (worker, { addressType, address, port }) => {
        // The types lack 'state'.
        heard[worker.id - 1] = [addressType, address, port === ports[worker.id - 1], (worker as { state?: string }).state];
        if (!--left) cluster.disconnect(() => say(heard));
      });
      for (const host of hosts) cluster.fork({ HOST_OF_IT: host });
    } else {
      const server = process.getBuiltinModule("node:net").createServer();
      server.listen({ port: ports[cluster.worker!.id - 1]!, host: process.env.HOST_OF_IT || undefined });
    }
  };
  // In Node they are real ports, so each must be one that was free.
  const inNode = run(t, proxy.url, clustered, await freePorts(3), { NODE_OPTIONS: "" });
  const here = run(t, proxy.url, clustered, await freePorts(3));
  const heard = await inNode.next();
  assert.equal(heard.length, 3);
  assert.deepEqual(await here.next(), heard);
  assert.deepEqual(await here.over, { code: 0, output: "" });
});

test("cp25_tls_client_of_a_node_program_gets_other_than_in_node", options, async (t) => {
  const proxy = await fakeProxy(t);
  // Servers of TLS in the program, and its own clients of them in every form.
  const clients = (say: Say, web: number, raw: number, two: number, quiet: number, nobody: number) => {
    const net = process.getBuiltinModule("node:net");
    const tls = process.getBuiltinModule("node:tls");
    const https = process.getBuiltinModule("node:https");
    const http2 = process.getBuiltinModule("node:http2");
    tls.DEFAULT_CIPHERS = "ADH-AES256-GCM-SHA384@SECLEVEL=0";
    tls.DEFAULT_MAX_VERSION = "TLSv1.2";
    const anon = { rejectUnauthorized: false, checkServerIdentity: () => undefined };
    const body = process.getBuiltinModule("node:crypto").randomBytes(3 << 20);
    const post = (host: string, agent: InstanceType<typeof https.Agent>) =>
      new Promise<unknown>((done) => {
        const request = https.request({ ...anon, host, port: web, method: "POST", agent }, (response) => {
          const got: Buffer[] = [];
          response.on("data", (data) => got.push(data)).on("end", () => done(Buffer.concat(got).equals(body)));
        });
        request.on("error", (error: NodeJS.ErrnoException) => done(error.code)).end(body);
      });
    const all = (socket: ReturnType<typeof tls.connect>) =>
      new Promise<unknown>((done) => {
        let got = "";
        socket.on("data", (data) => (got += data)).on("end", () => done(got));
        socket.on("error", (error: NodeJS.ErrnoException) => done(error.code));
      });
    const start = async () => {
      const kept = new https.Agent({ keepAlive: true, maxSockets: 1 });
      const hosts = [];
      for (const host of ["localhost", "127.0.0.1", "::1"]) hosts.push(await post(host, new https.Agent()));
      const twice = [await post("localhost", kept), await post("localhost", kept)];
      kept.destroy();
      let called = false;
      const forms = [
        await all(tls.connect(raw, anon)),
        await all(tls.connect(raw, "localhost", anon, () => (called = true))),
        await all(tls.connect({ ...anon, port: raw })),
        await all(tls.connect({ ...anon, socket: net.connect(raw) })),
        await all((await import("node:tls")).connect(raw, anon)),
        // Over a socket that is connected already.
        await new Promise((done) => {
          const socket = net.connect(raw);
          socket.once("connect", () => all(tls.connect({ ...anon, socket })).then(done));
        }),
        await all(tls.connect(raw, "localhost")), // the certificate is checked
      ];
      const events = await new Promise((done) => {
        const seen: unknown[] = [];
        const socket = tls.connect({ ...anon, port: raw }, () => seen.push("callback"));
        seen.push(socket.connecting);
        for (const name of ["connect", "ready", "secureConnect", "end", "close"]) {
          socket.on(name, () => {
            seen.push(name);
            if (name === "close") done(seen);
          });
        }
        socket.resume();
      });
      const refused = await all(tls.connect({ ...anon, port: nobody }));
      const gone = await new Promise((done) => {
        const socket = tls.connect({ ...anon, port: raw });
        socket.on("close", () => done("closed"));
        socket.destroy();
      });
      const silent = await new Promise((done) => {
        const socket = tls.connect({ ...anon, port: quiet, timeout: 100 });
        socket.on("timeout", () => {
          socket.destroy();
          done("timeout");
        });
      });
      const h2 = await new Promise((done) => {
        const session = http2.connect(`https://localhost:${two}`, anon);
        session.on("error", (error: NodeJS.ErrnoException) => done(error.code));
        let got = "";
        const stream = session.request({ ":path": "/" });
        stream.on("data", (data) => (got += data)).on("end", () => {
          done([got, session.alpnProtocol]);
          session.close();
        });
      });
      process.env.NODE_TLS_REJECT_UNAUTHORIZED = "0";
      const fetched = [];
      for (const host of ["localhost", "127.0.0.1"]) {
        fetched.push(await fetch(`https://${host}:${web}`, { method: "POST", body: host }).then((r) => r.text()));
      }
      say({ hosts, twice, forms, called, events, refused, gone, silent, h2, fetched });
      process.exit();
    };
    let ups = 0;
    const up = () => ++ups === 4 && start();
    https.createServer({ dhparam: "auto" }, (request, response) => request.pipe(response)).listen(web, up);
    tls.createServer({ dhparam: "auto" }, (c) => c.end("hello")).listen(raw, up);
    http2.createSecureServer({ dhparam: "auto" }, (_request, response) => response.end("two")).listen(two, up);
    net.createServer(() => {}).listen(quiet, up);
  };
  // Not the same ports: what the loaded one asks for must not be found by the other.
  const inNode = run(t, proxy.url, clients, await freePorts(5), { NODE_OPTIONS: "" });
  // Something that imported node:tls before the file was loaded gets its connect() too.
  const first = "data:text/javascript,import%20%22node:tls%22";
  const here = run(t, proxy.url, clients, await freePorts(5), { NODE_OPTIONS: `--import=${first} --import=${SERVE}` });
  const expected = {
    hosts: [true, true, true],
    twice: [true, true],
    forms: ["hello", "hello", "hello", "hello", "hello", "hello", "UNABLE_TO_GET_ISSUER_CERT"],
    called: true,
    events: [true, "connect", "ready", "callback", "secureConnect", "end", "close"],
    refused: "ECONNREFUSED",
    gone: "closed",
    silent: "timeout",
    h2: ["two", "h2"],
    fetched: ["localhost", "127.0.0.1"],
  };
  assert.deepEqual(await inNode.next(), expected);
  assert.deepEqual(await here.next(), expected);
});
