import { mkdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

const out = resolve(process.argv[2] ?? "api");
mkdirSync(out, { recursive: true });

const apis = [
  { name: "searchconsole", version: "v1", file: "searchconsole-v1.json" },
  { name: "chromeuxreport", version: "v1", file: "chromeuxreport-v1.json" },
  { name: "pagespeedonline", version: "v5", file: "pagespeedonline-v5.json" },
];
const pins = [];
for (const { name, version, file } of apis) {
  const res = await fetch(`https://${name}.googleapis.com/$discovery/rest?version=${version}`);
  if (!res.ok) throw new Error(`${name} ${version}: ${res.status} ${res.statusText}`);
  const text = await res.text();
  writeFileSync(`${out}/${file}`, text);
  pins.push(`${name} ${version} ${JSON.parse(text).revision}`);
}
writeFileSync(`${out}/discovery.version`, `${pins.join("\n")}\n`);
console.log(pins.join("\n"));
