// @ts-nocheck: a Node build script, and the project has no Node type definitions.
// Builds `licenses.json`, the list of third-party software shipped in the app
// with the text of each licence, shown by the Third-Party Licenses window.
//
// - Rust crates: those linked into the app binary for the platform being built
//   (dev and build dependencies, and procedural macros, are left out), found
//   with `cargo metadata`.
// - JavaScript packages: those actually bundled into the front end, taken from
//   the modules of the production build. In dev mode they are not known, and
//   the file only lists the Rust crates.
//
// Licence texts are read from the files each package ships. Packages that ship
// none get the standard text of their licence(s) instead.

import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, sep } from "node:path";
import { fileURLToPath } from "node:url";
import spdx from "spdx-license-list/full.js";

const GUI_DIR = dirname(dirname(fileURLToPath(import.meta.url)));
const TAURI_CRATE = "dmx-tester";
const LICENSE_FILE = /^(licen[cs]e|copying|notice|copyright)/i;

/** Licence files shipped at the root of a package directory. */
function licenseFiles(dir, extra) {
  const names = new Set(extra ? [extra] : []);
  for (const name of readdirSync(dir)) if (LICENSE_FILE.test(name)) names.add(name);
  const texts = [];
  for (const name of [...names].sort()) {
    const path = join(dir, name);
    try {
      if (statSync(path).isDirectory()) {
        for (const inner of readdirSync(path).sort()) texts.push(readFileSync(join(path, inner), "utf8"));
      } else {
        texts.push(readFileSync(path, "utf8"));
      }
    } catch {
      // Unreadable or missing: the standard text is used if nothing else is found.
    }
  }
  return texts;
}

/** Standard texts of the licences named in an SPDX expression. */
function standardTexts(expression, holders) {
  const ids = String(expression ?? "")
    .split(/\s+OR\s+|\s+AND\s+|\s+WITH\s+|\/|[()]/)
    .map((s) => s.trim())
    .filter((id) => spdx[id]);
  const copyright = holders ? `Copyright (c) ${holders}` : "Copyright (c) the authors";
  return [...new Set(ids)].map((id) =>
    spdx[id].licenseText
      .replace(/Copyright \(c\) <year> <copyright holders>/, copyright)
      .replace(/Copyright \(c\) <year> <owner>\.?/, copyright),
  );
}

function holdersOf(authors) {
  const names = (authors ?? []).map((a) => String(a).replace(/\s*<[^>]*>/, "").trim()).filter(Boolean);
  return names.join(", ");
}

/** The platform the app is built for: Tauri's target when it runs this build, else this machine. */
function buildTarget() {
  const target = process.env.TAURI_ENV_TARGET_TRIPLE;
  // A universal macOS app links the same crates as the Apple silicon one.
  if (target === "universal-apple-darwin") return "aarch64-apple-darwin";
  if (target) return target;
  const info = execFileSync("rustc", ["-vV"], { encoding: "utf8" });
  return /^host: (.+)$/m.exec(info)[1];
}

function rustPackages() {
  const metadata = JSON.parse(
    execFileSync(
      "cargo",
      ["metadata", "--format-version", "1", "--locked", "--filter-platform", buildTarget()],
      { cwd: GUI_DIR, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 },
    ),
  );
  const packages = new Map(metadata.packages.map((p) => [p.id, p]));
  const nodes = new Map(metadata.resolve.nodes.map((n) => [n.id, n]));
  const root = metadata.packages.find((p) => p.name === TAURI_CRATE);
  if (!root) throw new Error(`crate ${TAURI_CRATE} not found in cargo metadata`);

  // Walk the normal dependencies from the app crate.
  const linked = new Set();
  const stack = [root.id];
  while (stack.length) {
    const id = stack.pop();
    if (linked.has(id)) continue;
    const pkg = packages.get(id);
    if (pkg.targets.some((t) => t.kind.includes("proc-macro"))) continue; // runs at compile time only
    linked.add(id);
    for (const dep of nodes.get(id).deps) {
      if (dep.dep_kinds.some((k) => k.kind === null)) stack.push(dep.pkg);
    }
  }

  return [...linked]
    .map((id) => packages.get(id))
    .filter((p) => p.source) // our own workspace crates
    .map((p) => {
      const files = licenseFiles(dirname(p.manifest_path), p.license_file);
      return {
        name: p.name,
        version: p.version,
        license: p.license ?? (p.license_file ? "See licence text" : "Unknown"),
        url: p.repository ?? p.homepage ?? `https://crates.io/crates/${p.name}`,
        ecosystem: "Rust",
        texts: files.length ? files : standardTexts(p.license, holdersOf(p.authors)),
        standardText: !files.length,
      };
    });
}

function npmLicense(pkg) {
  if (typeof pkg.license === "string") return pkg.license;
  if (pkg.license?.type) return pkg.license.type;
  if (Array.isArray(pkg.licenses)) return pkg.licenses.map((l) => l.type ?? l).join(" OR ");
  return "Unknown";
}

function npmUrl(pkg) {
  const repo = typeof pkg.repository === "string" ? pkg.repository : pkg.repository?.url;
  if (repo) return repo.replace(/^git\+/, "").replace(/\.git$/, "").replace(/^git:\/\//, "https://");
  return pkg.homepage ?? `https://www.npmjs.com/package/${pkg.name}`;
}

/** Packages whose code is in the bundle, from the module paths it was built from. */
function npmPackages(moduleIds) {
  const dirs = new Set();
  for (const id of moduleIds) {
    const path = id.replace(/^\0/, "").split("?")[0];
    const at = path.lastIndexOf(`${sep}node_modules${sep}`);
    if (at < 0) continue;
    const rest = path.slice(at + 14).split(sep);
    const depth = rest[0].startsWith("@") ? 2 : 1;
    dirs.add(path.slice(0, at + 14) + rest.slice(0, depth).join(sep));
  }
  return [...dirs].map((dir) => {
    const pkg = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
    const files = licenseFiles(dir);
    const author = typeof pkg.author === "string" ? pkg.author : pkg.author?.name;
    return {
      name: pkg.name,
      version: pkg.version,
      license: npmLicense(pkg),
      url: npmUrl(pkg),
      ecosystem: "JavaScript",
      texts: files.length ? files : standardTexts(npmLicense(pkg), holdersOf(author ? [author] : [])),
      standardText: !files.length,
    };
  });
}

/**
 * Turns the package list into the file contents: identical licence texts are
 * stored once, with the packages that use them.
 */
function assemble(packages, frontendKnown) {
  const texts = [];
  const byKey = new Map();
  const list = packages
    .sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version))
    .map(({ texts: own, ...pkg }) => {
      const refs = own.map((text) => {
        const clean = text.replace(/\r\n?/g, "\n").replace(/^﻿/, "").trim();
        const key = clean.replace(/\s+/g, " ");
        if (!byKey.has(key)) {
          byKey.set(key, texts.length);
          texts.push(clean);
        }
        return byKey.get(key);
      });
      return { ...pkg, texts: [...new Set(refs)] };
    });
  return { frontendKnown, packages: list, texts };
}

/** Vite plugin: emits `licenses.json` in the client build, serves it in dev. */
export function thirdPartyLicenses() {
  let isClientBuild = false;
  let devJson = null;
  return {
    name: "third-party-licenses",
    configResolved(config) {
      isClientBuild = config.command === "build" && !config.build.ssr;
    },
    configureServer(server) {
      server.middlewares.use("/licenses.json", (_req, res) => {
        try {
          devJson ??= JSON.stringify(assemble(rustPackages(), false));
          res.setHeader("Content-Type", "application/json");
          res.end(devJson);
        } catch (e) {
          res.statusCode = 500;
          res.end(String(e));
        }
      });
    },
    generateBundle(_options, bundle) {
      if (!isClientBuild) return;
      const modules = Object.values(bundle).flatMap((chunk) =>
        chunk.type === "chunk" ? Object.keys(chunk.modules) : [],
      );
      const data = assemble([...rustPackages(), ...npmPackages(modules)], true);
      this.emitFile({ type: "asset", fileName: "licenses.json", source: JSON.stringify(data) });
    },
  };
}
