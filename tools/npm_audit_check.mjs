// Faza 49 (DEP-001): `npm audit` as a gate, for every package.
//
// `npm audit --omit=dev` would skip @sveltejs/kit and adapter-node: they
// are devDependencies here, but their code runs on the server in production.
// So everything counts, and what is accepted for now is listed with a
// reason and an end date in LisekMovie-Frontend/audit-exceptions.json:
//   { "GHSA-xxxx-xxxx-xxxx": { "package": "…", "reason": "…", "until": "2027-03-31" } }
//
// Usage (in LisekMovie-Frontend): node ../tools/npm_audit_check.mjs
// Exit code 1: an advisory without an exception, or an exception that ended.
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';

const run = spawnSync('npm', ['audit', '--json'], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, shell: process.platform === 'win32' });
let report;
try {
	report = JSON.parse(run.stdout);
} catch {
	console.error('npm audit gave no answer:\n' + run.stdout + run.stderr);
	process.exit(2);
}
if (!report.vulnerabilities) {
	console.error('npm audit failed:', report.message ?? report.error ?? report);
	process.exit(2);
}
const exceptions = JSON.parse(readFileSync('audit-exceptions.json', 'utf8'));
const today = new Date().toISOString().slice(0, 10);
const found = new Map();
for (const { via } of Object.values(report.vulnerabilities)) {
	for (const v of via) {
		if (typeof v === 'object') found.set(v.url.split('/').pop(), v);
	}
}
let bad = 0;
for (const [id, v] of found) {
	const accepted = exceptions[id];
	if (accepted && accepted.until >= today) {
		console.log(`accepted until ${accepted.until}: ${id} ${v.name} (${v.severity}): ${accepted.reason}`);
		continue;
	}
	bad++;
	console.error(`${accepted ? 'EXCEPTION ENDED' : 'NEW'}: ${id} ${v.name} ${v.range} (${v.severity}): ${v.title}`);
}
for (const id of Object.keys(exceptions)) {
	if (!found.has(id)) console.log(`no longer needed: ${id} (remove it from audit-exceptions.json)`);
}
console.log(`${found.size} advisories, ${bad} not accepted`);
process.exit(bad ? 1 : 0);
