import { spawnSync } from "node:child_process";
import { mkdirSync, rmSync } from "node:fs";
import { resolve } from "node:path";

const log = resolve("coverage/api/requests.log");
mkdirSync("coverage/api", { recursive: true });
rmSync(log, { force: true });

const run = (cmd, args, env = {}) =>
  spawnSync(cmd, args, { stdio: "inherit", env: { ...process.env, ...env } }).status ?? 1;

const tests = run("npx", ["vitest", "run", "--silent"], { SEARCH_CONSOLE_ENDPOINT_LOG: log });
if (tests !== 0) process.exit(tests);
process.exit(run("node", ["scripts/api-contract.mjs", "--log", log, ...process.argv.slice(2)]));
