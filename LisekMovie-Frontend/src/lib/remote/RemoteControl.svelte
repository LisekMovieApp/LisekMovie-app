<!--
  Faza 43 — the web app's end of the remote control. One socket per tab to
  `/api/notifications/socket` (independent of browser notifications), which
  announces the commands this app carries out. Commands are done and
  answered (`commands.ts`); messages show over everything
  (`RemoteMessage.svelte`). Reconnects with a growing pause; closes
  cleanly when the component goes.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page, updated } from '$app/state';
	import { safeCall } from '$lib/util/dispose';
	import { getSessionCookieClientSide } from '$lib/auth';
	import { player } from '$lib/player/player.svelte';
	import RemoteMessage from './RemoteMessage.svelte';
	import { SUPPORTED, handle, parseCommand, type Environment, type RemoteNotice } from './commands';

	let notices = $state<RemoteNotice[]>([]);

	const env: Environment = {
		videos: () => Array.from(document.querySelectorAll('video')),
		audio: {
			active: () => player.active,
			playing: () => player.playing,
			pause: () => player.pause(),
			resume: () => {
				if (!player.playing) player.toggle();
			},
			stop: () => player.clear(),
			seekBy: (s) => player.seek(player.time + s)
		},
		goHome: () => void goto(resolve('/')),
		leavePlayer: () => {
			if (page.url.pathname.startsWith('/watch') || page.url.pathname.startsWith('/tv'))
				void goto(resolve('/'));
		},
		reload: () => setTimeout(() => location.reload(), 300),
		show: (n) => (notices = [...notices.filter((x) => x.id !== n.id), n].slice(-3))
	};

	onMount(() => {
		let active = true;
		let socket: WebSocket | undefined;
		let timer: ReturnType<typeof setTimeout> | undefined;
		let retry = 2000;
		let connectedBefore = false;

		function connect() {
			const token = getSessionCookieClientSide();
			if (!active || !token) return;
			// eslint-disable-next-line svelte/prefer-svelte-reactivity -- one-off socket address
			const url = new URL('/api/notifications/socket', window.location.href);
			url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
			const current = new WebSocket(url);
			socket = current;
			current.onopen = () => current.send(JSON.stringify({ token, remote: SUPPORTED, app: 'web' }));
			current.onmessage = (event) => {
				if (!active || socket !== current) return;
				let data: unknown;
				try {
					data = JSON.parse(event.data);
				} catch {
					return;
				}
				if ((data as { type?: string })?.type === 'ready') {
					retry = 2000;
					// Faza 47: back after a restart: maybe a new version (the banner
					// shows at once instead of after the next poll).
					if (connectedBefore) void updated.check();
					connectedBefore = true;
					return;
				}
				if ((data as { type?: string })?.type === 'signed_out') {
					active = false;
					current.close();
					// The cookie stays: after a password change in this tab it holds the
					// new session already, and the login page then goes on to the app.
					window.location.assign('/login');
					return;
				}
				const command = parseCommand(data);
				if (!command) return;
				let ack;
				try {
					ack = handle(command, env);
				} catch {
					ack = { type: 'remote_ack', id: command.id, ok: false, error: 'failed' };
				}
				safeCall('remote ack', () => current.send(JSON.stringify(ack)));
			};
			current.onclose = () => {
				if (socket !== current || !active) return;
				timer = setTimeout(connect, retry);
				retry = Math.min(retry * 2, 60_000);
			};
		}

		connect();
		return () => {
			active = false;
			clearTimeout(timer);
			safeCall('close the remote socket', () => socket?.close());
		};
	});
</script>

{#each notices as notice (notice.id)}
	<RemoteMessage {notice} onclose={() => (notices = notices.filter((n) => n.id !== notice.id))} />
{/each}
