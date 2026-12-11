import { appendFileSync, mkdirSync } from "node:fs";
import { dirname } from "node:path";
import { vi } from "vitest";

const log = process.env.SEARCH_CONSOLE_ENDPOINT_LOG;
const wrapped = Symbol("endpointLog");

function append(lines: string) {
  mkdirSync(dirname(log!), { recursive: true });
  appendFileSync(log!, lines);
}

function fetchCalls(): any[][] {
  return (globalThis.fetch as any)?.mock?.calls ?? [];
}

function instrument(server: any) {
  if (server[wrapped]) return server;
  const register = server.tool.bind(server);
  server.tool = (...args: any[]) => {
    const name = args[0];
    const handler = args[args.length - 1];
    append(`${name}\t\t\t\n`);
    args[args.length - 1] = async (...handlerArgs: any[]) => {
      const before = fetchCalls().length;
      try {
        return await handler(...handlerArgs);
      } finally {
        let lines = "";
        for (const [url, init] of fetchCalls().slice(before)) {
          const u = new URL(String(url));
          lines += `${name}\t${init?.method ?? "GET"}\t${u.pathname}\t${u.search.slice(1)}\n`;
        }
        if (lines) append(lines);
      }
    };
    return register(...args);
  };
  server[wrapped] = true;
  return server;
}

const modules = {
  "../tools/analytics.js": "registerAnalyticsTools",
  "../tools/inspection.js": "registerInspectionTools",
  "../tools/sitemaps.js": "registerSitemapTools",
  "../tools/sites.js": "registerSitesTools",
  "../tools/webvitals.js": "registerWebVitalsTools",
} as const;

if (log) {
  for (const [path, name] of Object.entries(modules)) {
    vi.doMock(path, async (importOriginal) => {
      const original = (await importOriginal()) as Record<string, (...args: any[]) => unknown>;
      return {
        ...original,
        [name]: (server: any, ...rest: any[]) => original[name](instrument(server), ...rest),
      };
    });
  }
}
