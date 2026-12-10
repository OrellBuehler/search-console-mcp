import { createHash } from "node:crypto";
import { appendFileSync, readFileSync, writeFileSync } from "node:fs";
import { parseArgs } from "node:util";
import { loadDocs, operations } from "./discovery.mjs";

const { values: args } = parseArgs({
  options: {
    pinned: { type: "string", multiple: true },
    compare: { type: "string", multiple: true },
    used: { type: "string", default: "coverage/api/endpoints.json" },
    out: { type: "string" },
    "github-output": { type: "string" },
  },
});

const digest = (value) =>
  createHash("sha256").update(JSON.stringify(value)).digest("hex").slice(0, 12);
const diff = (a, b) => [...b].filter((x) => !a.has(x)).sort();

function flatten(node, path = "$") {
  const out = new Set();
  if (!node || typeof node !== "object") return out;
  if (node.$cycle) return new Set([`${path}: see ${node.$cycle}`]);
  for (const [name, child] of Object.entries(node.properties ?? {})) {
    for (const x of flatten(child, `${path}.${name}`)) out.add(x);
  }
  if (node.items) for (const x of flatten(node.items, `${path}[]`)) out.add(x);
  if (node.additionalProperties && typeof node.additionalProperties === "object") {
    for (const x of flatten(node.additionalProperties, `${path}{}`)) out.add(x);
  }
  if (node.type && !node.properties && !node.items) {
    const extra = node.enum ? ` enum ${JSON.stringify([...node.enum].sort())}` : "";
    out.add(`${path}: ${node.type}${extra}${node.format ? ` ${node.format}` : ""}`);
  } else if (node.properties || node.items) {
    out.add(`${path}: ${node.type}`);
  }
  return out;
}

function fieldChanges(label, before, after) {
  const a = flatten(before);
  const b = flatten(after);
  const added = diff(a, b);
  const removed = diff(b, a);
  const lines = [
    ...added.slice(0, 25).map((x) => `${label} +${x}`),
    ...removed.slice(0, 25).map((x) => `${label} -${x}`),
  ];
  if (added.length > 25 || removed.length > 25) lines.push(`${label} (more fields changed)`);
  return lines;
}

function changes(before, after, detail) {
  const what = [];
  for (const field of ["http", "deprecated", "scopes"]) {
    if (JSON.stringify(before[field]) !== JSON.stringify(after[field])) {
      what.push(`${field} ${JSON.stringify(before[field])} → ${JSON.stringify(after[field])}`);
    }
  }
  if (JSON.stringify(before.paths) !== JSON.stringify(after.paths)) {
    what.push(`path ${JSON.stringify(before.paths)} → ${JSON.stringify(after.paths)}`);
  }
  const added = diff(new Set(before.params), new Set(after.params));
  const removed = diff(new Set(after.params), new Set(before.params));
  if (added.length || removed.length) {
    what.push(
      `params${added.length ? ` +${JSON.stringify(added)}` : ""}${removed.length ? ` -${JSON.stringify(removed)}` : ""}`,
    );
  }
  for (const field of ["request", "response"]) {
    if (digest(before[field]) !== digest(after[field])) {
      if (detail) what.push(...fieldChanges(field, before[field], after[field]));
      else what.push(`${field} schema`);
    }
  }
  return what;
}

function report(pinned, other, used) {
  const old = operations([pinned]);
  const next = operations([other]);
  const added = [...next.keys()].filter((k) => !old.has(k)).sort();
  const removed = [...old.keys()].filter((k) => !next.has(k)).sort();
  const changed = new Map();
  for (const k of [...old.keys()].filter((k) => next.has(k)).sort()) {
    const what = changes(old.get(k), next.get(k), used.has(k));
    if (what.length) changed.set(k, what);
  }
  const usedRemoved = removed.filter((k) => used.has(k));
  const usedChanged = [...changed].filter(([k]) => used.has(k));
  const lines = [
    `### ${pinned.name} ${pinned.version}: revision ${pinned.revision} → ${other.revision}`,
    "",
    `${added.length} added, ${removed.length} removed, ${changed.size} changed methods.`,
    "",
  ];
  if (usedRemoved.length || usedChanged.length) {
    lines.push("**Methods the tools use that changed:**", "");
    for (const k of usedRemoved)
      lines.push(`- \`${k}\` removed (tools: ${used.get(k).join(", ")})`);
    for (const [k, what] of usedChanged) {
      lines.push(`- \`${k}\` (tools: ${used.get(k).join(", ")})`, ...what.map((x) => `  - ${x}`));
    }
    lines.push("");
  } else {
    lines.push("No method the tools use changed.", "");
  }
  const sections = [
    ["Added", added.map((k) => `- \`${k}\`: ${next.get(k).http} ${next.get(k).paths[0]}`)],
    ["Removed", removed.filter((k) => !used.has(k)).map((k) => `- \`${k}\``)],
  ];
  for (const [title, items] of sections) {
    if (items.length) {
      lines.push(
        `<details><summary>${title} (${items.length})</summary>`,
        "",
        ...items,
        "",
        "</details>",
        "",
      );
    }
  }
  const unused = [...changed].filter(([k]) => !used.has(k));
  if (unused.length) {
    lines.push(`<details><summary>Changed, not used by the tools (${unused.length})</summary>`, "");
    lines.push(
      ...unused.map(([k, what]) => `- \`${k}\`: ${what.join("; ")}`),
      "",
      "</details>",
      "",
    );
  }
  const surface = Boolean(
    usedRemoved.length || usedChanged.length || added.length || removed.length,
  );
  return { text: lines.join("\n"), surface };
}

const used = new Map(JSON.parse(readFileSync(args.used, "utf8")).map((e) => [e.id, e.tools]));
const pinned = loadDocs(args.pinned);
const compare = loadDocs(args.compare);
const sections = [`## Search Console API drift (${used.size} methods used by the tools)`, ""];
let surfaceChanged = false;
let revisionChanged = false;
pinned.forEach((doc, i) => {
  const { text, surface } = report(doc, compare[i], used);
  sections.push(text);
  surfaceChanged ||= surface;
  revisionChanged ||= doc.revision !== compare[i].revision;
});
const text = sections.join("\n");
console.log(text);
if (args.out) writeFileSync(args.out, `${text}\n`);
if (args["github-output"]) {
  appendFileSync(
    args["github-output"],
    `surface_changed=${surfaceChanged}\nrevision_changed=${revisionChanged}\n`,
  );
}
