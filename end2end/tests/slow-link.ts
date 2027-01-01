import net from "node:net";
import { test as base } from "@playwright/test";
import { BASE } from "./helpers";

/** One direction of one connection, on its way through the link. */
type Flow = { from: net.Socket; to: net.Socket; waiting: number; closed: boolean };

/**
 * A TCP proxy in front of the server under test, with one speed limit for everything that
 * passes through it in both directions together, as on Wi-Fi, where both share the same air.
 * With `wired`, each direction has that speed for itself, as on a cable. There is no limit
 * until `limit` is called, so the page itself loads fast. With `maxDataSockets`, connections
 * for test data after that many are dropped. With `maxBytes`, the page is told that the server
 * takes no larger requests.
 */
export async function slowLink(opts: { maxDataSockets?: number; wired?: boolean; maxBytes?: number } = {}) {
  const target = new URL(BASE);
  type Lane = { queue: { flow: Flow; data: Buffer }[]; budget: number };
  const lanes: Lane[] = Array.from({ length: opts.wired ? 2 : 1 }, () => ({ queue: [], budget: 0 }));
  const sockets = new Set<net.Socket>();
  const dataClients = new Set<net.Socket>();
  let bytesPerMs = Infinity;
  let dataSockets = 0;

  /** How much one direction may have waiting: 20 ms of the link, as in a real router. */
  const room = () => Math.min(Math.max(bytesPerMs * 20, 16_384), 1_048_576);

  const send = ({ flow, data }: { flow: Flow; data: Buffer }) => {
    flow.to.write(data, () => {
      flow.waiting -= data.length;
      if (flow.closed && flow.waiting === 0) flow.to.destroy();
      else if (flow.waiting < room()) flow.from.resume();
    });
  };

  // The link: sends what waits, oldest first, as fast as the limit allows.
  let last = performance.now();
  const timer = setInterval(() => {
    const now = performance.now();
    for (const lane of lanes) {
      const limited = bytesPerMs !== Infinity;
      lane.budget = limited ? Math.min(lane.budget + (now - last) * bytesPerMs, bytesPerMs * 20) : Infinity;
      while (lane.queue.length > 0 && lane.budget > 0) {
        const next = lane.queue.shift()!;
        lane.budget -= next.data.length;
        send(next);
      }
      // Time in which nothing was sent can't be made up for with a burst.
      if (limited && lane.queue.length === 0) lane.budget = Math.min(lane.budget, 0);
      if (!limited) lane.budget = 0;
    }
    last = now;
  }, 2);

  /** Puts `maxBytes` in the place of the server's own limit, in as many characters. */
  const withLimit = (data: Buffer) => {
    const key = '"max_bytes_per_request":';
    const at = opts.maxBytes ? data.indexOf(key) + key.length : 0;
    if (at < key.length) return data;
    const digits = /^\d+/.exec(data.subarray(at, at + 20).toString("latin1"))![0].length;
    data.write(String(opts.maxBytes).padStart(digits), at, "latin1");
    return data;
  };

  const pipe = (from: net.Socket, to: net.Socket, { queue }: Lane, change = (data: Buffer) => data) => {
    const flow: Flow = { from, to, waiting: 0, closed: false };
    from.on("data", (received: Buffer) => {
      const data = change(received);
      flow.waiting += data.length;
      if (flow.waiting >= room()) from.pause();
      if (bytesPerMs === Infinity && queue.length === 0) return send({ flow, data });
      for (let i = 0; i < data.length; i += 16_384)
        queue.push({ flow, data: data.subarray(i, i + 16_384) });
    });
    from.on("error", () => to.destroy());
    from.on("close", () => {
      flow.closed = true;
      if (flow.waiting === 0) to.destroy();
    });
  };

  const server = net.createServer((client) => {
    client.once("data", (first: Buffer) => {
      client.pause();
      if (first.subarray(0, 12).toString() === "GET /ws/data") {
        if (++dataSockets > (opts.maxDataSockets ?? Infinity)) return client.destroy();
        dataClients.add(client);
      }
      const upstream = net.connect(Number(target.port || 80), target.hostname);
      sockets.add(upstream);
      upstream.setNoDelay(true);
      client.setNoDelay(true);
      pipe(client, upstream, lanes[0]);
      pipe(upstream, client, lanes[lanes.length - 1], withLimit);
      client.unshift(first);
      client.resume();
    });
    client.on("error", () => client.destroy());
    sockets.add(client);
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));

  return {
    url: `http://localhost:${(server.address() as net.AddressInfo).port}`,
    /** Limits both directions together, in megabits per second. */
    limit(mbps: number) {
      bytesPerMs = (mbps * 1e6) / 8 / 1000;
    },
    /** Breaks the open connections for test data; returns how many there were. */
    dropData() {
      const open = [...dataClients].filter((s) => !s.destroyed);
      for (const s of open) s.destroy();
      return open.length;
    },
    async close() {
      clearInterval(timer);
      for (const s of sockets) s.destroy();
      await new Promise<void>((done) => server.close(() => done()));
    },
  };
}

/** `test` with a `slowLink` that is closed after the test, also when the test fails. */
export const test = base.extend<{ slowLink: typeof slowLink }>({
  slowLink: async ({}, use) => {
    const links: Awaited<ReturnType<typeof slowLink>>[] = [];
    await use(async (opts) => {
      const link = await slowLink(opts);
      links.push(link);
      return link;
    });
    for (const link of links) await link.close();
  },
});
