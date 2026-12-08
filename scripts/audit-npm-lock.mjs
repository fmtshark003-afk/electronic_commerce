#!/usr/bin/env node
import fs from "node:fs";
import path from "node:path";

const ALLOWED = new Set([
  "0BSD",
  "Apache-2.0",
  "BSD-2-Clause",
  "BSD-3-Clause",
  "BlueOak-1.0.0",
  "CC0-1.0",
  "CC-BY-3.0",
  "CC-BY-4.0",
  "ISC",
  "MIT",
  "Python-2.0",
  "Unlicense",
  "WTFPL",
  "Zlib"
]);

const ATTRIBUTION = new Set(["CC-BY-3.0", "CC-BY-4.0", "Python-2.0"]);
const CLARIFICATIONS = {
  "baoyu-md@0.1.1": {
    expression: "MIT AND WTFPL",
    evidence: "upstream utils/article_renderer/BAOYU-LICENSE and DOOCS-LICENSE"
  },
  "slick@1.12.2": {
    expression: "MIT",
    evidence: "upstream package-lock.json declares MIT (http://mootools.net/license.txt)"
  }
};

function parseExpression(raw) {
  const cleaned = String(raw || "")
    .replace(/\([^)]*https?:\/\/[^)]*\)/gi, "")
    .replace(/[()]/g, " ")
    .trim();
  return cleaned
    .split(/\s+(?:AND|OR|WITH)\s+/i)
    .map((item) => item.trim())
    .filter(Boolean);
}

function readLock(file) {
  const absolute = path.resolve(file);
  const lock = JSON.parse(fs.readFileSync(absolute, "utf8"));
  const packages = [];
  for (const [packagePath, entry] of Object.entries(lock.packages || {})) {
    if (!packagePath || !packagePath.includes("node_modules/")) continue;
    if (!includeDev && entry.dev === true) continue;
    const name = packagePath.slice(packagePath.lastIndexOf("node_modules/") + "node_modules/".length);
    const version = entry.version || "unknown";
    const key = `${name}@${version}`;
    const clarification = CLARIFICATIONS[key];
    const declared = entry.license || (Array.isArray(entry.licenses)
      ? entry.licenses.map((item) => item.type || item).join(" AND ")
      : "");
    const expression = clarification?.expression || declared;
    const ids = parseExpression(expression);
    const missing = !expression || ids.length === 0;
    const unsupported = ids.filter((id) => !ALLOWED.has(id));
    packages.push({
      name,
      version,
      path: packagePath,
      declaredLicense: declared || null,
      licenseExpression: expression || null,
      evidence: clarification?.evidence || "package-lock.json metadata",
      missing,
      unsupported,
      attributionRequired: ids.some((id) => ATTRIBUTION.has(id))
    });
  }
  return { file: absolute, project: lock.name || path.basename(path.dirname(absolute)), packages };
}

const args = process.argv.slice(2);
const includeDev = args.includes("--include-dev");
if (includeDev) args.splice(args.indexOf("--include-dev"), 1);
const outputIndex = args.indexOf("--output");
const outputPath = outputIndex >= 0 ? args[outputIndex + 1] : null;
if (outputIndex >= 0) args.splice(outputIndex, 2);
if (args.length === 0) {
  process.stderr.write("Usage: node scripts/audit-npm-lock.mjs [--output report.json] package-lock.json [...]\n");
  process.exit(2);
}

const reports = args.map(readLock);
const allPackages = reports.flatMap((report) => report.packages);
const missing = allPackages.filter((pkg) => pkg.missing);
const unsupported = allPackages.filter((pkg) => pkg.unsupported.length > 0);
const report = {
  schemaVersion: 1,
  policy: includeDev
    ? "Build dependency inventory; all declared SPDX identifiers are classified, but dev-only entries are not shipped."
    : "Production dependency gate; all declared SPDX identifiers in an expression must be allowlisted.",
  includesDevelopmentDependencies: includeDev,
  projects: reports,
  totals: {
    packages: allPackages.length,
    missingLicenseMetadata: missing.length,
    unsupportedLicenseExpressions: unsupported.length,
    attributionRequired: allPackages.filter((pkg) => pkg.attributionRequired).length
  },
  blocking: !includeDev && (missing.length > 0 || unsupported.length > 0)
};
const json = JSON.stringify(report, null, 2) + "\n";
if (outputPath) fs.writeFileSync(path.resolve(outputPath), json);
else process.stdout.write(json);
if (report.blocking) process.exitCode = 1;
