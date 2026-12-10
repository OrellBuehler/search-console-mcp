import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { parseArgs } from "node:util";
import { DOCS, loadDocs, loadVersion, match, operations } from "./discovery.mjs";

const GAPS = "spec gaps";
const { values: args } = parseArgs({
  options: {
    log: { type: "string", default: "coverage/api/requests.log" },
    scope: { type: "string", default: "api-scope.txt" },
    version: { type: "string", default: "api/discovery.version" },
    out: { type: "string", default: "coverage/api/endpoints.json" },
    summary: { type: "string" },
  },
});

function readScope(path) {
  const rules = [];
  let section = null;
  for (const raw of readFileSync(path, "utf8").split("\n")) {
    const line = raw.split("#", 1)[0].trim();
    if (!line) continue;
    if (line.startsWith("[")) section = line.replace(/^\[|\]$/g, "");
    else rules.push({ section, pattern: line });
  }
  return rules;
}

function globMatches(pattern, id) {
  const regex = pattern.split("*").map((p) => p.replace(/[.+?^${}()|[\]\\]/g, "\\$&"));
  return new RegExp(`^${regex.join(".*")}$`).test(id);
}

const pins = loadVersion(args.version);
const docs = loadDocs(Object.values(DOCS));
const problems = [];
for (const [name, path] of Object.entries(DOCS)) {
  const doc = docs[Object.keys(DOCS).indexOf(name)];
  const actual = `${doc.version} ${doc.revision}`;
  if (pins[name] !== actual) {
    problems.push(`${path} is ${actual}, ${args.version} says ${pins[name]}`);
  }
}
const ops = operations(docs);
const rules = readScope(args.scope);
const tools = new Map();
const used = new Map();

for (const line of readFileSync(args.log, "utf8").split("\n")) {
  if (!line) continue;
  const [tool, method, path, query] = line.split("\t");
  if (!tools.has(tool)) tools.set(tool, 0);
  if (!method) continue;
  tools.set(tool, tools.get(tool) + 1);
  const id = match(ops, method, path);
  if (!id) {
    problems.push(`${tool}: ${method} ${path} is not in the discovery document`);
    continue;
  }
  if (!used.has(id)) used.set(id, new Set());
  used.get(id).add(tool);
  const op = ops.get(id);
  if (op.deprecated) problems.push(`${tool}: ${id} is deprecated`);
  for (const name of new URLSearchParams(query ?? "").keys()) {
    if (!op.query.has(name)) problems.push(`${tool}: ${id} has no query parameter ${name}`);
  }
}

for (const [tool, calls] of tools) {
  if (calls === 0) problems.push(`${tool}: no test calls it, so its endpoints are unknown`);
}

const hits = new Map(rules.filter((r) => r.section !== GAPS).map((r) => [r, 0]));
const excluded = new Map();
const uncovered = [];
for (const id of ops.keys()) {
  if (used.has(id)) continue;
  const rule = [...hits.keys()].find((r) => globMatches(r.pattern, id));
  if (rule) {
    hits.set(rule, hits.get(rule) + 1);
    excluded.set(id, rule.section);
  } else {
    uncovered.push(id);
  }
}
for (const [rule, count] of hits) {
  if (count === 0) problems.push(`${args.scope}: ${rule.pattern} matches no method without a tool`);
}
for (const id of uncovered.sort()) {
  problems.push(`${id} has no tool and is not listed in ${args.scope}`);
}

const known = new Set(rules.filter((r) => r.section === GAPS).map((r) => r.pattern));
const found = [...new Set(problems)].sort();
const unknown = found.filter((p) => !known.has(p));
const stale = [...known].filter((p) => !found.includes(p)).sort();
const reported = [
  ...unknown,
  ...stale.map((p) => `${args.scope}: known problem no longer occurs: ${p}`),
];

mkdirSync(dirname(args.out), { recursive: true });
writeFileSync(
  args.out,
  JSON.stringify(
    [...used]
      .sort(([a], [b]) => a.localeCompare(b))
      .map(([id, t]) => ({ id, tools: [...t].sort() })),
    null,
    1,
  ),
);

const counts = {};
for (const section of excluded.values()) counts[section] = (counts[section] ?? 0) + 1;
const revisions = docs.map((d) => `${d.name} ${d.version} rev ${d.revision}`).join(", ");
const lines = [
  `## Search Console API coverage (${revisions})`,
  "",
  [
    `${ops.size} methods: ${used.size} used by ${tools.size} tools`,
    ...Object.entries(counts)
      .sort()
      .map(([s, n]) => `${n} ${s}`),
    `${uncovered.length} unaccounted for.`,
  ].join(", "),
  "",
];
if (reported.length)
  lines.push(`**${reported.length} problems**`, "", ...reported.map((p) => `- ${p}`), "");
const text = lines.join("\n");
console.log(text);
if (args.summary) appendFileSync(args.summary, `${text}\n`);
process.exit(reported.length ? 1 : 0);
