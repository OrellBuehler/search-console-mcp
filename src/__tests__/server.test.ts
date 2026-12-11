import { describe, it, expect } from "vitest";
import { GoogleSearchConsoleClient } from "../gsc/client.js";
import { createServer } from "../server.js";

function toolNames(allowDestructive: boolean, webVitals = false) {
  const client = new GoogleSearchConsoleClient(async () => "tok");
  const server = createServer(
    client,
    client,
    "https://example.com/",
    allowDestructive,
    webVitals ? { crux: client, pagespeed: client } : undefined,
  );
  return Object.keys((server as any)._registeredTools).sort();
}

describe("createServer", () => {
  it("registers the delete tools only when destructive tools are allowed", () => {
    const safe = toolNames(false);
    const all = toolNames(true);
    expect(safe).not.toContain("delete_site");
    expect(safe).not.toContain("delete_sitemap");
    expect(all).toEqual([...safe, "delete_sitemap", "delete_site"].sort());
  });

  it("registers the web vitals tools only when an API key is configured", () => {
    const without = toolNames(true);
    const withKey = toolNames(true, true);
    expect(without).not.toContain("get_core_web_vitals");
    expect(withKey).toEqual([...without, "get_core_web_vitals", "run_pagespeed"].sort());
  });
});
