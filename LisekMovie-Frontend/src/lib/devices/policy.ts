/**
 * Faza 37 — the version policy of the client apps as form rows and back:
 * `{"android": {"min": "0.3.0", "recommended": "0.5.0", "url": "…", "message": "…"}}`.
 * Empty fields are left out; an app with no field set is not in the policy.
 */
export const POLICY_APPS = ['android', 'androidtv', 'desktop', 'ios', 'web'] as const;
const FIELDS = ['min', 'recommended', 'url', 'message'] as const;

export interface PolicyRow {
	app: (typeof POLICY_APPS)[number];
	min: string;
	recommended: string;
	url: string;
	message: string;
}

export function rowsFromPolicy(policy: Record<string, Record<string, string>> | null | undefined): PolicyRow[] {
	return POLICY_APPS.map((app) => {
		const p = policy?.[app] ?? {};
		return { app, min: p.min ?? '', recommended: p.recommended ?? '', url: p.url ?? '', message: p.message ?? '' };
	});
}

export function policyFromRows(rows: PolicyRow[]): Record<string, Record<string, string>> {
	const out: Record<string, Record<string, string>> = {};
	for (const row of rows) {
		const entry: Record<string, string> = {};
		for (const field of FIELDS) {
			const value = row[field].trim();
			if (value) entry[field] = value;
		}
		if (Object.keys(entry).length) out[row.app] = entry;
	}
	return out;
}
