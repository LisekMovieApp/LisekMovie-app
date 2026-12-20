<!--
  Faza 43 — "Wyślij wiadomość": a title, the text, how long it stays on
  the screen, info or warning, and whether a video pauses meanwhile.
  The target (one session, an account's sessions, everybody online) comes
  from the caller. The server cuts and cleans the text again.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Modal from '$lib/components/Modal.svelte';
	import type { CommandRequest } from './api';

	const TITLE_MAX = 80;
	const TEXT_MAX = 500;

	let {
		target,
		onclose,
		onsend
	}: {
		/** What the message goes to, already described for the title. */
		target: { label: string; session_id?: string; user_id?: string; all?: boolean };
		onclose: () => void;
		onsend: (request: CommandRequest) => Promise<void>;
	} = $props();

	let title = $state('');
	let text = $state('');
	let duration = $state(10);
	let level = $state<'info' | 'warning'>('info');
	let pauseVideo = $state(false);
	let busy = $state(false);

	const DURATIONS = [5, 10, 30, 60, 0];

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (!text.trim()) return;
		busy = true;
		try {
			await onsend({
				command: 'message',
				session_id: target.session_id,
				user_id: target.user_id,
				all: target.all,
				title: title.slice(0, TITLE_MAX),
				text: text.slice(0, TEXT_MAX),
				level,
				duration_seconds: duration,
				pause_video: pauseVideo
			});
		} finally {
			busy = false;
		}
	}
</script>

<Modal
	title={t('dashboard.message.title', { target: target.label })}
	{onclose}
	onsubmit={submit}
	{busy}
	dirty={text.length > 0}
>
	<div class="space-y-4">
		<label class="block text-sm">
			<span class="text-neutral-300">{t('dashboard.message.heading')}</span>
			<input
				class="mt-1 w-full rounded-lg border border-white/15 bg-black/30 px-3 py-2 text-white focus:border-gold focus:outline-none"
				maxlength={TITLE_MAX}
				bind:value={title}
				placeholder={t('dashboard.message.heading_placeholder')}
			/>
		</label>
		<label class="block text-sm">
			<span class="text-neutral-300">{t('dashboard.message.text')}</span>
			<textarea
				class="mt-1 h-28 w-full resize-none rounded-lg border border-white/15 bg-black/30 px-3 py-2 text-white focus:border-gold focus:outline-none"
				maxlength={TEXT_MAX}
				required
				bind:value={text}
				data-testid="message-text"></textarea>
			<span class="mt-1 block text-right text-xs text-neutral-500">{text.length}/{TEXT_MAX}</span>
		</label>
		<div class="grid gap-3 sm:grid-cols-2">
			<label class="block text-sm">
				<span class="text-neutral-300">{t('dashboard.message.duration')}</span>
				<select
					class="mt-1 w-full rounded-lg border border-white/15 bg-black/30 px-3 py-2 text-white"
					bind:value={duration}
				>
					{#each DURATIONS as d (d)}
						<option value={d}
							>{d === 0
								? t('dashboard.message.until_closed')
								: t('dashboard.message.seconds', { n: d })}</option
						>
					{/each}
				</select>
			</label>
			<fieldset class="text-sm">
				<legend class="text-neutral-300">{t('dashboard.message.level')}</legend>
				<div class="mt-2 flex gap-4">
					<label class="flex items-center gap-2"
						><input type="radio" bind:group={level} value="info" />{t(
							'dashboard.message.info'
						)}</label
					>
					<label class="flex items-center gap-2"
						><input type="radio" bind:group={level} value="warning" />{t(
							'dashboard.message.warning'
						)}</label
					>
				</div>
			</fieldset>
		</div>
		<label class="flex items-center gap-2 text-sm text-neutral-300">
			<input type="checkbox" bind:checked={pauseVideo} />{t('dashboard.message.pause_video')}
		</label>
		<p class="text-xs text-neutral-500">{t('dashboard.message.plain_text')}</p>
	</div>
	{#snippet footer()}
		<div class="flex justify-end gap-2">
			<button
				type="button"
				class="rounded-lg px-4 py-2 text-neutral-300 hover:text-white"
				onclick={onclose}>{t('dashboard.cancel')}</button
			>
			<button
				type="submit"
				class="rounded-lg bg-gold px-4 py-2 font-semibold text-black hover:brightness-110 disabled:opacity-50"
				disabled={busy || !text.trim()}
				data-testid="message-send"
			>
				{t('dashboard.message.send')}
			</button>
		</div>
	{/snippet}
</Modal>
