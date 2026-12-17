#!/usr/bin/env node
// Standalone Node client for the isolated CLI. Boite fills the private address when writing this file.
const socket = new WebSocket('BOITE_CLI_ENDPOINT');
socket.binaryType = 'arraybuffer';
socket.onopen = () => {
  socket.send(JSON.stringify({ cwd: process.cwd(), argv: process.argv.slice(2) }));
  process.stdin.on('data', chunk => socket.send(chunk));
  process.stdin.on('end', () => socket.send('eof'));
};
socket.onmessage = ({ data }) => {
  const bytes = Buffer.from(data);
  (bytes[0] === 1 ? process.stdout : process.stderr).write(bytes.subarray(1));
};
socket.onclose = ({ code, reason }) => {
  process.stdin.pause();
  process.exitCode = code === 1000 ? Number(reason) : 1;
  if (code !== 1000) console.error(reason || 'The isolated Boite CLI disconnected');
};
