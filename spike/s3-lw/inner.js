// First process inside the sandbox: loopback relays to host sockets or pipes, then the real command with the same stdio.
//   node inner.js '{"<port>":"<unix socket or \\\\.\\pipe\\name>"}' <exe> <args...>
const net = require("net"), { spawn } = require("child_process");
const ports = Object.entries(JSON.parse(process.argv[2])), [exe, ...args] = process.argv.slice(3);
Promise.all(ports.map(([port, path]) => new Promise((ok) => {
  const s = net.createServer({ allowHalfOpen: true }, (c) => {
    const u = net.connect({ path, allowHalfOpen: true });
    c.pipe(u).pipe(c); c.on("error", () => u.destroy()); u.on("error", () => c.destroy()); u.on("close", () => c.destroy()); c.on("close", () => u.destroy());
  });
  s.on("error", (e) => { console.error(`relay ${port}: ${e.code}`); ok(); });
  s.listen(+port, "127.0.0.1", ok);
}))).then(() => {
  const p = spawn(exe, args, { stdio: "inherit" });
  p.on("error", (e) => { console.error(`inner spawn: ${e.message}`); process.exit(127); });
  p.on("exit", (c, s) => process.exit(c ?? 128));
});
