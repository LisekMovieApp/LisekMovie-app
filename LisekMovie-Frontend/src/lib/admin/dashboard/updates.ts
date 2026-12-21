/**
 * Faza 43/45 — how to update, by type of installation (docs/AKTUALIZACJE.md).
 * The panel only shows these commands; nothing runs by itself.
 *
 * Faza 45: a build from source follows a branch (commits), so its commands
 * update that branch; the release tag is used for the releases check.
 */
import type { ServerInfo, UpdateStatus } from './api';

type Installation = ServerInfo['installation'];

export interface Target {
	/** The release to install (releases check). */
	tag?: string | null;
	/** The branch to update to (commits check). */
	branch?: string | null;
}

export function updateCommands(install: Installation, target: Target | string | null): string[] {
	const { tag = null, branch = null } =
		typeof target === 'string' || target === null ? { tag: target } : target;
	const prefix = install.prefix ?? '/opt/lisekmovie';
	switch (install.kind) {
		case 'docker':
			// The image is built from the sources next to docker-compose.yml.
			return [
				'# ' + 'w folderze z docker-compose.yml / in the folder with docker-compose.yml',
				...(branch ? [`git checkout ${branch}`, `git pull --ff-only origin ${branch}`] : ['git pull']),
				'LISEK_GIT_COMMIT=$(git rev-parse HEAD) docker compose up -d --build',
				'# lub / or: sudo bash update-linux.sh'
			];
		case 'deb':
			return ['sudo apt update', 'sudo apt install --only-upgrade lisekmovie'];
		case 'release':
			return [`sudo bash ${prefix}/update-linux.sh`];
		case 'source':
			if (install.prefix) return [`sudo bash ${prefix}/update-linux.sh`];
			return [
				'git fetch origin --tags',
				...(branch
					? [`git checkout ${branch}`, `git pull --ff-only origin ${branch}`]
					: [`git checkout ${tag ?? '<tag>'}`]),
				'(cd LisekMovie-Backend && cargo build --release --locked -p lisek-server)',
				'(cd LisekMovie-Frontend && npm ci && npm run build)',
				'# restart / uruchom ponownie'
			];
		default:
			return [
				`# https://github.com/LisekMovieApp/LisekMovie-app/releases${tag ? `/tag/${tag}` : ''}`
			];
	}
}

/** The target of an update status: its branch (commits) or its release (releases). */
export function targetOf(status: UpdateStatus | null): Target {
	if (!status) return {};
	return status.mode === 'commits'
		? { branch: status.details.branch ?? null }
		: { tag: status.latest?.tag ?? null };
}

/** "Szczegóły sprawdzania" as plain text (for "Kopiuj szczegóły"); never a token. */
export function detailsText(status: UpdateStatus, build: ServerInfo['build']): string {
	const d = status.details;
	const lines: [string, string | number | boolean | null | undefined][] = [
		['state', status.state],
		['reason', status.reason],
		['mode', status.mode],
		['version', status.current],
		['repo', d.repo],
		['local_commit', d.local_commit ?? 'unknown'],
		['local_branch', d.local_branch],
		['dirty', build.dirty],
		['tracked_branch', d.branch],
		['remote_commit', d.remote_commit],
		['comparison', d.comparison],
		['behind_by', status.behind_by],
		['ahead_by', status.ahead_by],
		['http_status', d.http_status],
		['rate', d.rate_remaining != null ? `${d.rate_remaining}/${d.rate_limit ?? '?'}` : null],
		['rate_reset', d.rate_reset],
		['not_modified', d.not_modified],
		['token', d.token],
		['install', d.install_kind ? `${d.install_kind} (${d.install_evidence.join(', ')})` : null],
		['checked_at', status.checked_at],
		['last_success_at', status.last_success_at],
		['duration_ms', d.duration_ms]
	];
	return [
		...lines.filter(([, v]) => v !== null && v !== undefined && v !== '').map(([k, v]) => `${k}: ${v}`),
		...d.endpoints.map((e) => `GET ${e}`)
	].join('\n');
}
