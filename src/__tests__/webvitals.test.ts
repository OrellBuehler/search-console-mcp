import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { z } from "zod";
import { GoogleSearchConsoleClient, CRUX_BASE_URL, PAGESPEED_BASE_URL } from "../gsc/client.js";
import { registerWebVitalsTools } from "../tools/webvitals.js";

type Handler = (args: any) => Promise<{ content: { text?: string }[]; isError?: boolean }>;

function collect(defaultSite?: string) {
  const tools = new Map<string, Handler>();
  const schemas = new Map<string, Record<string, z.ZodTypeAny>>();
  registerWebVitalsTools(
    {
      tool: (n: string, _d: string, s: Record<string, z.ZodTypeAny>, h: Handler) => {
        tools.set(n, h);
        schemas.set(n, s);
      },
    } as any,
    new GoogleSearchConsoleClient(async () => "key", CRUX_BASE_URL, 30000, "apiKey"),
    new GoogleSearchConsoleClient(async () => "key", PAGESPEED_BASE_URL, 30000, "apiKey"),
    defaultSite,
  );
  return { tools, schemas };
}

function resp(body: unknown = {}) {
  const text = JSON.stringify(body);
  return {
    ok: true,
    status: 200,
    statusText: "OK",
    text: () => Promise.resolve(text),
    json: () => Promise.resolve(JSON.parse(text)),
  };
}

function notFound() {
  return {
    ok: false,
    status: 404,
    statusText: "Not Found",
    text: () => Promise.resolve('{"error":{"message":"chrome ux report data not found"}}'),
  };
}

const RECORD = {
  record: {
    key: { origin: "https://example.com" },
    metrics: {
      largest_contentful_paint: {
        histogram: [{ start: 0, end: 2500, density: 0.8 }],
        percentiles: { p75: 2100 },
      },
    },
    collectionPeriod: { firstDate: { year: 2026, month: 7, day: 1 } },
  },
};

const PAGESPEED = {
  id: "https://example.com/",
  analysisUTCTimestamp: "2026-08-23T12:00:00.000Z",
  loadingExperience: { overall_category: "FAST" },
  originLoadingExperience: { overall_category: "AVERAGE" },
  lighthouseResult: {
    requestedUrl: "https://example.com/",
    finalUrl: "https://example.com/",
    lighthouseVersion: "12.0.0",
    categories: { performance: { id: "performance", title: "Performance", score: 0.87 } },
    audits: {
      "largest-contentful-paint": {
        id: "largest-contentful-paint",
        title: "Largest Contentful Paint",
        score: 0.7,
        scoreDisplayMode: "numeric",
        numericValue: 3100,
        numericUnit: "millisecond",
        displayValue: "3.1 s",
      },
      "render-blocking-resources": {
        id: "render-blocking-resources",
        title: "Eliminate render-blocking resources",
        score: 0.5,
        scoreDisplayMode: "metricSavings",
        displayValue: "Potential savings of 300 ms",
      },
      "unused-css-rules": {
        id: "unused-css-rules",
        title: "Reduce unused CSS",
        score: 0.4,
        scoreDisplayMode: "numeric",
        displayValue: "Potential savings of 40 KiB",
      },
      "is-on-https": {
        id: "is-on-https",
        title: "Uses HTTPS",
        score: 1,
        scoreDisplayMode: "binary",
      },
    },
  },
};

describe("web vitals tools", () => {
  let mockFetch: ReturnType<typeof vi.fn>;
  const { tools, schemas } = collect("https://example.com/section/");
  beforeEach(() => {
    mockFetch = vi.fn();
    vi.stubGlobal("fetch", mockFetch);
  });
  afterEach(() => vi.restoreAllMocks());

  it("get_core_web_vitals queries an origin with the API key header", async () => {
    mockFetch.mockResolvedValueOnce(resp(RECORD));
    const res = await tools.get("get_core_web_vitals")!({
      origin: "https://example.com",
      form_factor: "PHONE",
      metrics: ["largest_contentful_paint"],
    });
    const [url, options] = mockFetch.mock.calls[0];
    expect(new URL(url).pathname).toBe("/v1/records:queryRecord");
    expect(new URL(url).search).toBe("");
    expect(options.method).toBe("POST");
    expect(options.headers["X-Goog-Api-Key"]).toBe("key");
    expect(JSON.parse(options.body)).toEqual({
      origin: "https://example.com",
      formFactor: "PHONE",
      metrics: ["largest_contentful_paint"],
    });
    const payload = JSON.parse(res.content[0].text!);
    expect(payload.origin).toBe("https://example.com");
    expect(payload.current.record.metrics.largest_contentful_paint.percentiles.p75).toBe(2100);
    expect(payload.history).toBeUndefined();
  });

  it("get_core_web_vitals queries a url", async () => {
    mockFetch.mockResolvedValueOnce(resp(RECORD));
    await tools.get("get_core_web_vitals")!({ url: "https://example.com/pricing" });
    expect(JSON.parse(mockFetch.mock.calls[0][1].body)).toEqual({
      url: "https://example.com/pricing",
    });
  });

  it("get_core_web_vitals defaults to the origin of the default site", async () => {
    mockFetch.mockResolvedValueOnce(resp(RECORD));
    await tools.get("get_core_web_vitals")!({});
    expect(JSON.parse(mockFetch.mock.calls[0][1].body)).toEqual({
      origin: "https://example.com",
    });
  });

  it("get_core_web_vitals fetches the history when asked", async () => {
    mockFetch
      .mockResolvedValueOnce(resp(RECORD))
      .mockResolvedValueOnce(resp({ record: { collectionPeriods: [{}], metrics: {} } }));
    const res = await tools.get("get_core_web_vitals")!({
      origin: "https://example.com",
      include_history: true,
      history_periods: 10,
    });
    const [url, options] = mockFetch.mock.calls[1];
    expect(new URL(url).pathname).toBe("/v1/records:queryHistoryRecord");
    expect(JSON.parse(options.body)).toEqual({
      origin: "https://example.com",
      collectionPeriodCount: 10,
    });
    expect(JSON.parse(res.content[0].text!).history.record.collectionPeriods).toHaveLength(1);
  });

  it("get_core_web_vitals reports missing data instead of failing", async () => {
    mockFetch.mockResolvedValueOnce(notFound());
    const res = await tools.get("get_core_web_vitals")!({ url: "https://example.com/rare" });
    expect(res.isError).toBeUndefined();
    expect(JSON.parse(res.content[0].text!).current.found).toBe(false);
  });

  it("get_core_web_vitals rejects origin with url and a missing target", async () => {
    const both = await tools.get("get_core_web_vitals")!({
      origin: "https://example.com",
      url: "https://example.com/a",
    });
    expect(both.isError).toBe(true);
    const none = await collect("sc-domain:example.com").tools.get("get_core_web_vitals")!({});
    expect(none.isError).toBe(true);
    expect(none.content[0].text).toContain("No origin or url given");
    expect(mockFetch).not.toHaveBeenCalled();
  });

  it("get_core_web_vitals surfaces other API errors", async () => {
    mockFetch.mockResolvedValueOnce({
      ok: false,
      status: 403,
      statusText: "Forbidden",
      text: () => Promise.resolve("API key not valid"),
    });
    const res = await tools.get("get_core_web_vitals")!({ origin: "https://example.com" });
    expect(res.isError).toBe(true);
    expect(res.content[0].text).toContain("403");
  });

  it("get_core_web_vitals limits history_periods to 1-40", () => {
    const schema = schemas.get("get_core_web_vitals")!;
    expect(schema.history_periods.safeParse(40).success).toBe(true);
    expect(schema.history_periods.safeParse(41).success).toBe(false);
  });

  it("run_pagespeed sends repeated category params and summarizes the result", async () => {
    mockFetch.mockResolvedValueOnce(resp(PAGESPEED));
    const res = await tools.get("run_pagespeed")!({
      url: "https://example.com/",
      strategy: "MOBILE",
      categories: ["PERFORMANCE", "SEO"],
      locale: "de",
    });
    const [url, options] = mockFetch.mock.calls[0];
    const parsed = new URL(url);
    expect(parsed.pathname).toBe("/pagespeedonline/v5/runPagespeed");
    expect(options.method ?? "GET").toBe("GET");
    expect(options.headers["X-Goog-Api-Key"]).toBe("key");
    expect(parsed.searchParams.get("url")).toBe("https://example.com/");
    expect(parsed.searchParams.get("strategy")).toBe("MOBILE");
    expect(parsed.searchParams.getAll("category")).toEqual(["PERFORMANCE", "SEO"]);
    expect(parsed.searchParams.get("locale")).toBe("de");
    const payload = JSON.parse(res.content[0].text!);
    expect(payload.categories.performance).toEqual({ title: "Performance", score: 0.87 });
    expect(payload.lab).toEqual([
      {
        id: "largest-contentful-paint",
        title: "Largest Contentful Paint",
        score: 0.7,
        numericValue: 3100,
        numericUnit: "millisecond",
        displayValue: "3.1 s",
      },
    ]);
    expect(payload.failedAudits.map((a: { id: string }) => a.id)).toEqual(["unused-css-rules"]);
    expect(payload.loadingExperience.overall_category).toBe("FAST");
    expect(payload.originLoadingExperience.overall_category).toBe("AVERAGE");
  });

  it("run_pagespeed sends only the url by default and reports errors", async () => {
    mockFetch.mockResolvedValueOnce(resp({}));
    await tools.get("run_pagespeed")!({ url: "https://example.com/" });
    expect(new URL(mockFetch.mock.calls[0][0]).search).toBe("?url=https%3A%2F%2Fexample.com%2F");
    mockFetch.mockResolvedValueOnce({
      ok: false,
      status: 429,
      statusText: "Too Many Requests",
      text: () => Promise.resolve("quota"),
    });
    const res = await tools.get("run_pagespeed")!({ url: "https://example.com/" });
    expect(res.isError).toBe(true);
  });
});
