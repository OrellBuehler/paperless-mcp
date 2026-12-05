import { existsSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..");

export function nodeRoot() {
  if (process.env.PARITY_NODE_ROOT) return resolve(process.env.PARITY_NODE_ROOT);
  const candidates = [repoRoot];
  try {
    const common = execFileSync("git", ["rev-parse", "--git-common-dir"], {
      cwd: repoRoot,
      encoding: "utf8",
    }).trim();
    candidates.push(dirname(resolve(repoRoot, common)));
  } catch {}
  for (const dir of candidates) {
    if (existsSync(join(dir, "dist", "index.js")) && existsSync(join(dir, "node_modules")))
      return dir;
  }
  throw new Error(
    "Node original not found: run `npm ci && npm run build` or set PARITY_NODE_ROOT to a built checkout",
  );
}
