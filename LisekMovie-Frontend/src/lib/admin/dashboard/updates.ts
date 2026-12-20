/**
 * Faza 43 — how to update, by type of installation (docs/AKTUALIZACJE.md).
 * The panel only shows these commands; nothing runs by itself.
 */
import type { ServerInfo } from './api';

type Installation = ServerInfo['installation'];

export function updateCommands(install: Installation, tag: string | null): string[] {
	const prefix = install.prefix ?? '/opt/lisekmovie';
	switch (install.kind) {
		case 'docker':
			// The image is built from the sources next to docker-compose.yml.
			return [
				'# ' + 'w folderze z docker-compose.yml / in the folder with docker-compose.yml',
				'git pull',
				'docker compose up -d --build',
				'# lub / or: sudo bash update-linux.sh'
			];
		case 'deb':
			return ['sudo apt update', 'sudo apt install --only-upgrade lisekmovie'];
		case 'release':
			return [`sudo bash ${prefix}/update-linux.sh`];
		case 'source':
			return install.prefix
				? [`sudo bash ${prefix}/update-linux.sh`]
				: [
						'git fetch --tags',
						`git checkout ${tag ?? '<tag>'}`,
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
