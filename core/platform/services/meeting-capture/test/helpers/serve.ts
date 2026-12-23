import type http from 'node:http';
import type net from 'node:net';
import { afterEach } from 'vitest';

const running: http.Server[] = [];
const open = new Set<net.Socket>();

afterEach(async () => {
  for (const socket of open) socket.destroy();
  for (const server of running.splice(0)) await new Promise<void>((resolve) => server.close(() => resolve()));
});

/** Starts a server on a free loopback port, closes it after the test, and answers its address. */
export async function listen(server: http.Server): Promise<string> {
  running.push(server);
  server.on('connection', (socket: net.Socket) => {
    open.add(socket);
    socket.once('close', () => open.delete(socket));
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  return `http://127.0.0.1:${(server.address() as net.AddressInfo).port}`;
}
