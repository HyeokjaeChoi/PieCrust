// Opens the window of the `gui-replay` example once, with images and links that point at a server here.
// Fails if it does not take in the session, dies, or connects.   open-window.mjs <gui-replay binary>
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { connect, createServer } from 'node:net';
import { setTimeout as wait } from 'node:timers/promises';

let connections = 0;
const server = createServer((socket) => {
  connections += 1;
  socket.destroy();
});
await once(server.listen(0, '127.0.0.1'), 'listening');
const { port } = server.address();

const app = spawn(process.argv[2], {
  env: { ...process.env, REPLAY: `links http://127.0.0.1:${port}` },
  stdio: ['ignore', 'pipe', 'inherit'],
});
const ended = once(app, 'exit').then(([code, signal]) => `it ended with ${signal ?? code}`);
const attached = (async () => {
  for await (const text of app.stdout.setEncoding('utf8')) if (text.includes('attached')) return 'attached';
  return ended;
})();

let result = await Promise.race([attached, ended, wait(60_000, 'it did not take in the session')]);
// Nothing tells when an image would have been fetched, so give it time.
if (result === 'attached') result = await Promise.race([ended, wait(3_000, 'open')]);
app.kill();
const fromApp = connections;
// Shows that the server does count.
connect(port, '127.0.0.1').on('error', () => {}).resume();
await once(server, 'connection');

console.log(`window: ${result}, connections: ${fromApp}, with one of our own: ${connections}`);
process.exit(result === 'open' && fromApp === 0 && connections === 1 ? 0 : 1);
