import { readFileSync } from "node:fs";

export const DOCS = {
  searchconsole: "api/searchconsole-v1.json",
  chromeuxreport: "api/chromeuxreport-v1.json",
  pagespeedonline: "api/pagespeedonline-v5.json",
};
const DROP = new Set(["description", "enumDescriptions", "annotations", "id"]);

export function loadDocs(paths) {
  return paths.map((p) => JSON.parse(readFileSync(p, "utf8")));
}

export function loadVersion(path) {
  const pins = {};
  for (const line of readFileSync(path, "utf8").split("\n")) {
    if (!line.trim()) continue;
    const [name, version, revision] = line.trim().split(/\s+/);
    pins[name] = `${version} ${revision}`;
  }
  return pins;
}

function* walk(resource) {
  yield* Object.values(resource.methods ?? {});
  for (const child of Object.values(resource.resources ?? {})) yield* walk(child);
}

function resolve(doc, node, stack = []) {
  if (Array.isArray(node)) return node.map((v) => resolve(doc, v, stack));
  if (node && typeof node === "object") {
    if ("$ref" in node) {
      if (stack.includes(node.$ref)) return { $cycle: node.$ref };
      return resolve(doc, doc.schemas?.[node.$ref] ?? {}, [...stack, node.$ref]);
    }
    return Object.fromEntries(
      Object.entries(node)
        .filter(([k]) => !DROP.has(k))
        .map(([k, v]) => [k, resolve(doc, v, stack)]),
    );
  }
  return node;
}

function variablePattern(name, params) {
  const pattern = params[name]?.pattern;
  return pattern ? pattern.replace(/^\^/, "").replace(/\$$/, "") : null;
}

const escape = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

function templateRegex(template, params) {
  const out = template
    .replace(/^\//, "")
    .split(/(\{[^}]+\})/)
    .map((part) => {
      if (!part.startsWith("{")) return escape(part);
      const name = part.replace(/[{}+]/g, "");
      return variablePattern(name, params) ?? (part.startsWith("{+") ? ".+" : "[^/:]+");
    })
    .join("");
  return new RegExp(`^${out}$`);
}

function specificity(template, params) {
  let score = template.replace(/\{[^}]+\}/g, "").length;
  for (const [, name] of template.matchAll(/\{\+?([^}]+)\}/g)) {
    score += (variablePattern(name, params) ?? "").replace(/[^A-Za-z0-9]/g, "").length;
  }
  return score;
}

export function operations(docs) {
  const ops = new Map();
  for (const doc of docs) {
    const globals = Object.keys(doc.parameters ?? {});
    for (const method of walk(doc)) {
      const paths = [method.path];
      for (const protocol of Object.values(method.mediaUpload?.protocols ?? {})) {
        if (protocol.path.startsWith("/upload/")) paths.push(protocol.path);
      }
      const params = method.parameters ?? {};
      ops.set(method.id, {
        id: method.id,
        http: method.httpMethod,
        paths,
        pathParams: params,
        query: new Set([
          ...Object.entries(params)
            .filter(([, p]) => p.location === "query")
            .map(([n]) => n),
          ...globals,
        ]),
        deprecated: Boolean(method.deprecated),
        params: Object.entries(params)
          .map(
            ([n, p]) =>
              `${p.location}:${n}${p.required ? "!" : ""}:${p.type}${p.enum ? JSON.stringify(p.enum) : ""}`,
          )
          .sort(),
        request: resolve(doc, method.request ?? {}),
        response: resolve(doc, method.response ?? {}),
        scopes: method.scopes ?? [],
      });
    }
  }
  return ops;
}

export function match(ops, http, path) {
  const target = path.replace(/^\//, "");
  let best = null;
  for (const op of ops.values()) {
    if (op.http !== http) continue;
    for (const template of op.paths) {
      if (!templateRegex(template, op.pathParams).test(target)) continue;
      const score = specificity(template, op.pathParams);
      if (!best || score > best.score) best = { score, id: op.id };
    }
  }
  return best?.id ?? null;
}
