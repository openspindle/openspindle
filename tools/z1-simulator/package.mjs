// Stage only the simulator and its locked runtime dependencies, even in a checkout
// with a development node_modules. The installed app imports server.ts directly.
import { execFileSync } from "node:child_process"
import { cpSync, mkdirSync, readdirSync, rmSync } from "node:fs"
import { basename, isAbsolute, join } from "node:path"
import { pathToFileURL } from "node:url"

const stage = process.argv[2]
if (!stage || !isAbsolute(stage) || basename(stage) !== "bundle-z1-simulator")
  throw new Error("Expected the simulator staging folder under Cargo's target directory")

rmSync(stage, { recursive: true, force: true })
mkdirSync(stage, { recursive: true })
for (const file of readdirSync(import.meta.dirname)) {
  if (file.endsWith(".ts") || ["shared", "package.json", "package-lock.json"].includes(file))
    cpSync(join(import.meta.dirname, file), join(stage, file), { recursive: true })
}

execFileSync("npm", ["ci", "--omit=dev", "--ignore-scripts", "--no-audit", "--no-fund"], {
  cwd: stage,
  shell: process.platform === "win32",
  stdio: "inherit",
})
await import(pathToFileURL(join(stage, "server.ts")).href)
