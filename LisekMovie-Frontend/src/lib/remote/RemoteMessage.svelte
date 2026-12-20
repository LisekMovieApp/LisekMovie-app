<!--
  Faza 43 — a message from the administrator over everything: the page,
  the player, a full-screen video (the overlay moves into the full-screen
  element). Plain text only.

  - "OK" (Enter on a TV remote, a tap, Esc) closes it; it also closes by
    itself after its time, unless it waits for the user.
  - With `pauseVideo` a playing video waits while it shows and goes on after.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { safeCall } from '$lib/util/dispose';
	import Icon from '$lib/components/Icon.svelte';
	import type { RemoteNotice } from './commands';

	let { notice, onclose }: { notice: RemoteNotice; onclose: () => void } = $props();

	let root = $state<HTMLElement>();
	let ok = $state<HTMLButtonElement>();

	onMount(() => {
		// Inside the full-screen element, if any: otherwise it would be hidden.
		const host = document.fullscreenElement ?? document.body;
		if (root && root.parentElement !== host) host.appendChild(root);
		ok?.focus();
		const paused: HTMLMediaElement[] = [];
		if (notice.pauseVideo) {
			for (const v of document.querySelectorAll('video')) {
				if (!v.paused) {
					v.pause();
					paused.push(v);
				}
			}
		}
		const timer = notice.seconds > 0 ? setTimeout(onclose, notice.seconds * 1000) : undefined;
		const keys = (e: KeyboardEvent) => {
			if (e.key === 'Escape') onclose();
		};
		window.addEventListener('keydown', keys);
		return () => {
			clearTimeout(timer);
			window.removeEventListener('keydown', keys);
			for (const v of paused) safeCall('resume video after a message', () => v.play());
		};
	});
</script>

<div
	bind:this={root}
	class="remote-message fixed inset-0 z-[2147483000] flex items-center justify-center bg-black/70 p-4"
	role="alertdialog"
	aria-modal="true"
	aria-labelledby="remote-message-title"
	aria-describedby="remote-message-text"
	data-testid="remote-message"
>
	<div
		class="w-full max-w-lg rounded-2xl border p-6 text-white shadow-2xl {notice.level === 'warning'
			? 'border-amber-400/60 bg-[#2a1f0a]'
			: 'border-gold/50 bg-[#141414]'}"
	>
		<p
			class="flex items-center gap-2 text-sm font-semibold {notice.level === 'warning'
				? 'text-amber-300'
				: 'text-gold'}"
		>
			<Icon name={notice.level === 'warning' ? 'alert' : 'message'} class="size-5" />{t(
				'remote.from_admin'
			)}
		</p>
		{#if notice.title}<h2 id="remote-message-title" class="mt-3 text-xl font-bold md:text-2xl">
				{notice.title}
			</h2>{:else}<h2 id="remote-message-title" class="sr-only">{t('remote.from_admin')}</h2>{/if}
		<p
			id="remote-message-text"
			class="mt-2 whitespace-pre-line text-base text-neutral-100 md:text-lg"
		>
			{notice.text}
		</p>
		<div class="mt-6 flex justify-end">
			<button
				bind:this={ok}
				type="button"
				class="rounded-xl bg-gold px-6 py-2.5 font-semibold text-base text-black focus-visible:outline-4 focus-visible:outline-white"
				onclick={onclose}
				data-testid="remote-message-ok"
			>
				{t('remote.ok')}
			</button>
		</div>
	</div>
</div>

<style>
	.remote-message {
		animation: appear 0.18s ease-out;
	}
	@keyframes appear {
		from {
			opacity: 0;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.remote-message {
			animation: none;
		}
	}
</style>
