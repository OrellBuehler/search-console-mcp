import { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { z } from "zod";
import type { GoogleSearchConsoleClient } from "../gsc/client.js";
import { ok, err } from "../gsc/format.js";

interface CruxBody {
  origin?: string;
  url?: string;
  formFactor?: string;
  metrics?: string[];
  collectionPeriodCount?: number;
}

interface PagespeedAudit {
  id?: string;
  title?: string;
  score?: number | null;
  scoreDisplayMode?: string;
  numericValue?: number;
  numericUnit?: string;
  displayValue?: string;
}

interface PagespeedResponse {
  id?: string;
  analysisUTCTimestamp?: string;
  loadingExperience?: unknown;
  originLoadingExperience?: unknown;
  lighthouseResult?: {
    requestedUrl?: string;
    finalUrl?: string;
    fetchTime?: string;
    lighthouseVersion?: string;
    runWarnings?: unknown[];
    runtimeError?: unknown;
    categories?: Record<string, { id?: string; title?: string; score?: number | null }>;
    audits?: Record<string, PagespeedAudit>;
  };
}

const KEY_AUDITS = [
  "first-contentful-paint",
  "largest-contentful-paint",
  "total-blocking-time",
  "cumulative-layout-shift",
  "speed-index",
  "interactive",
  "server-response-time",
];

function originOf(site?: string): string | undefined {
  const value = (site || "").trim();
  if (!/^https?:\/\//i.test(value)) return undefined;
  return new URL(value).origin;
}

async function lookup<T>(run: () => Promise<T>): Promise<T | { found: false; message: string }> {
  try {
    return await run();
  } catch (e) {
    if (/^Error: 404 /.test(String(e))) {
      return {
        found: false,
        message:
          "The Chrome UX Report has no data for this origin or URL (not enough real-user traffic). Try the origin instead of a URL, or another form factor.",
      };
    }
    throw e;
  }
}

function summarize(res: PagespeedResponse) {
  const lh = res.lighthouseResult ?? {};
  const audits = lh.audits ?? {};
  const pick = (a: PagespeedAudit) => ({
    id: a.id,
    title: a.title,
    score: a.score,
    numericValue: a.numericValue,
    numericUnit: a.numericUnit,
    displayValue: a.displayValue,
  });
  return {
    id: res.id,
    analysisUTCTimestamp: res.analysisUTCTimestamp,
    requestedUrl: lh.requestedUrl,
    finalUrl: lh.finalUrl,
    fetchTime: lh.fetchTime,
    lighthouseVersion: lh.lighthouseVersion,
    runWarnings: lh.runWarnings,
    runtimeError: lh.runtimeError,
    categories: Object.fromEntries(
      Object.entries(lh.categories ?? {}).map(([k, c]) => [k, { title: c.title, score: c.score }]),
    ),
    lab: KEY_AUDITS.filter((id) => audits[id]).map((id) => pick(audits[id])),
    failedAudits: Object.values(audits)
      .filter(
        (a) =>
          (a.scoreDisplayMode === "binary" || a.scoreDisplayMode === "numeric") &&
          typeof a.score === "number" &&
          a.score < 0.9 &&
          !KEY_AUDITS.includes(a.id ?? ""),
      )
      .map(pick),
    loadingExperience: res.loadingExperience,
    originLoadingExperience: res.originLoadingExperience,
  };
}

export function registerWebVitalsTools(
  server: McpServer,
  crux: GoogleSearchConsoleClient,
  pagespeed: GoogleSearchConsoleClient,
  defaultSiteUrl?: string,
) {
  server.tool(
    "get_core_web_vitals",
    "Real-user Core Web Vitals for an origin or a single URL from the Chrome UX Report (CrUX) API: field data from Chrome users over a rolling 28-day window, the same data as the Search Console Core Web Vitals report. Returns record.metrics keyed by metric name (largest_contentful_paint, interaction_to_next_paint, cumulative_layout_shift, first_contentful_paint, experimental_time_to_first_byte, ...), each with a histogram of good / needs-improvement / poor densities and percentiles.p75 (the value Google assesses), plus record.collectionPeriod and urlNormalizationDetails. Good / poor thresholds at p75: LCP 2500 / 4000 ms, INP 200 / 500 ms, CLS 0.1 / 0.25, FCP 1800 / 3000 ms, TTFB 800 / 1800 ms. Pass exactly one of origin or url (URL-level data needs enough traffic; otherwise found is false - fall back to the origin); with neither, the origin of GOOGLE_SEARCH_CONSOLE_SITE_URL is used when it is a URL-prefix property. Omit form_factor for all devices combined. Set include_history to also get the timeseries (weekly collection periods) in history.record: collectionPeriods[] plus per-metric percentilesTimeseries.p75s[] and histogramTimeseries[].densities[], index-aligned with collectionPeriods. Needs GOOGLE_API_KEY. For lab-based diagnostics of one URL use run_pagespeed.",
    {
      origin: z
        .string()
        .optional()
        .describe("Origin to look up, e.g. 'https://example.com' (all pages aggregated)"),
      url: z
        .string()
        .optional()
        .describe("Single page URL to look up, e.g. 'https://example.com/pricing'"),
      form_factor: z
        .enum(["PHONE", "DESKTOP", "TABLET", "ALL_FORM_FACTORS"])
        .optional()
        .describe("Device class (default: all device classes combined)"),
      metrics: z
        .array(z.string())
        .optional()
        .describe(
          "Restrict the response to these metrics, e.g. ['largest_contentful_paint','interaction_to_next_paint','cumulative_layout_shift']. Also: first_contentful_paint, first_input_delay, experimental_time_to_first_byte (default: every metric with data)",
        ),
      include_history: z
        .boolean()
        .optional()
        .describe("Also fetch the timeseries of past collection periods (default: false)"),
      history_periods: z
        .number()
        .int()
        .min(1)
        .max(40)
        .optional()
        .describe("Number of weekly collection periods in the history (default: 25, max 40)"),
    },
    async ({ origin, url, form_factor, metrics, include_history, history_periods }) => {
      try {
        if (origin && url) throw new Error("Pass either origin or url, not both.");
        const target: CruxBody = url ? { url } : { origin };
        if (!target.url && !target.origin) {
          const fallback = originOf(defaultSiteUrl);
          if (!fallback) {
            throw new Error(
              "No origin or url given. Pass origin (e.g. 'https://example.com') or url, or set GOOGLE_SEARCH_CONSOLE_SITE_URL to a URL-prefix property.",
            );
          }
          target.origin = fallback;
        }
        const body: CruxBody = {
          ...target,
          formFactor: form_factor,
          metrics,
        };
        const current = await lookup(() => crux.post("/records:queryRecord", body));
        if (!include_history) return ok({ ...target, current });
        const history = await lookup(() =>
          crux.post("/records:queryHistoryRecord", {
            ...body,
            collectionPeriodCount: history_periods,
          }),
        );
        return ok({ ...target, current, history });
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "run_pagespeed",
    "Run a PageSpeed Insights (Lighthouse) analysis of one public URL. Takes 10-60 seconds. Returns categories (0-1 scores, performance by default), lab (Lighthouse metric audits: first-contentful-paint, largest-contentful-paint, total-blocking-time, cumulative-layout-shift, speed-index, interactive, server-response-time, each with numericValue, numericUnit and displayValue), failedAudits (audits scoring below 0.9 with the fix title and displayValue), and loadingExperience / originLoadingExperience (the CrUX field data for the page and its origin). Lab data is a single simulated load and varies between runs; for real-user data over time use get_core_web_vitals. Needs GOOGLE_API_KEY.",
    {
      url: z.string().describe("Public URL to analyze, e.g. 'https://example.com/pricing'"),
      strategy: z
        .enum(["MOBILE", "DESKTOP"])
        .optional()
        .describe("Device to emulate (default: DESKTOP, the API default)"),
      categories: z
        .array(
          z.enum(["PERFORMANCE", "ACCESSIBILITY", "BEST_PRACTICES", "SEO", "AGENTIC_BROWSING"]),
        )
        .optional()
        .describe("Lighthouse categories to run (default: PERFORMANCE only)"),
      locale: z
        .string()
        .optional()
        .describe("Locale for the audit titles and display values, e.g. 'de' (default: en)"),
    },
    async ({ url, strategy, categories, locale }) => {
      try {
        const params = new URLSearchParams({ url });
        if (strategy) params.set("strategy", strategy);
        for (const c of categories ?? []) params.append("category", c);
        if (locale) params.set("locale", locale);
        const res = await pagespeed.get<PagespeedResponse>(`/runPagespeed?${params}`);
        return ok(summarize(res));
      } catch (e) {
        return err(e);
      }
    },
  );
}
