<!--
  Faza 43 — "Teraz online": every session seen in the last 24 hours, the
  online ones first, with what each one does and the remote controls.

  - The state on a card comes from the app's answer, never from an
    assumption: after "Pauza" the card shows what the app reported, or "brak
    odpowiedzi aplikacji" after 5 s.
  - A command the app does not know is greyed out with the reason.
  - Sign-out and blocking use the Faza 37 endpoints, after a confirmation.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Icon, { type IconName } from '$lib/components/Icon.svelte';
	import Avatar from '$lib/components/Avatar.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import { avatarUrl } from '$lib/stats/api';
	import { withWidth } from '$lib/media/api';
	import { avatarSrc } from '$lib/users/profile';
	import Tile from './Tile.svelte';
	import MessageModal from './MessageModal.svelte';
	import type { Poll } from './poll.svelte';
	import {
		blockDevice,
		errorKey,
		sendCommand,
		signOutSession,
		type CommandRequest,
		type Delivery,
		type SessionCard,
		type SessionsResponse
	} from './api';
	import {
		appIcon,
		clock,
		commandAvailable,
		doing,
		kindIcon,
		matches,
		playState,
		progress
	} from './format';

	let {
		poll,
		token,
		collapsed,
		ontoggle
	}: {
		poll: Poll<SessionsResponse>;
		token: string;
		collapsed: boolean;
		ontoggle: (id: string) => void;
	} = $props();

	let query = $state('');
	let showRecent = $state(false);
	/** The last answer per session: shown on its card until the next refresh. */
	let answers = $state<Record<string, { text: string; tone: 'ok' | 'bad' }>>({});
	let busy = $state<Record<string, boolean>>({});
	let messageTarget = $state<{
		label: string;
		session_id?: string;
		user_id?: string;
		all?: boolean;
	} | null>(null);
	let confirm = $state<{ title: string; text: string; run: () => Promise<void> } | null>(null);

	const data = $derived(poll.data);
	const online = $derived((data?.sessions ?? []).filter((s) => s.online && matches(s, query)));
	const recent = $derived((data?.sessions ?? []).filter((s) => !s.online && matches(s, query)));

	function outcomeText(d: Delivery): { text: string; tone: 'ok' | 'bad' } {
		const ok = d.outcome === 'ok' || d.outcome === 'queued';
		const state = d.state ? ` · ${t(`dashboard.remote.state.${d.state}`)}` : '';
		return {
			text: t(`dashboard.remote.outcome.${d.outcome}`) + (d.outcome === 'ok' ? state : ''),
			tone: ok ? 'ok' : 'bad'
		};
	}

	async function run(card: SessionCard, request: CommandRequest) {
		busy = { ...busy, [card.session_id]: true };
		try {
			const result = await sendCommand(token, request);
			const d = result.deliveries[0];
			answers = {
				...answers,
				[card.session_id]: d
					? outcomeText(d)
					: { text: t('dashboard.remote.outcome.offline'), tone: 'bad' }
			};
			poll.retry();
		} catch (e) {
			answers = { ...answers, [card.session_id]: { text: t(errorKey(e)), tone: 'bad' } };
		} finally {
			busy = { ...busy, [card.session_id]: false };
		}
	}

	async function sendMessage(request: CommandRequest) {
		const result = await sendCommand(token, request);
		const ok = result.deliveries.filter((d) => d.outcome === 'ok' || d.outcome === 'queued').length;
		if (request.session_id) {
			const d = result.deliveries[0];
			answers = {
				...answers,
				[request.session_id]: d ? outcomeText(d) : { text: '', tone: 'bad' }
			};
		} else {
			broadcastResult = t('dashboard.message.sent_to', { ok, total: result.deliveries.length });
		}
		messageTarget = null;
	}

	let broadcastResult = $state('');

	function unsupported(card: SessionCard): string {
		return card.connected ? t('dashboard.remote.unsupported') : t('dashboard.remote.not_connected');
	}

	export function messageAll() {
		messageTarget = { label: t('dashboard.message.everybody'), all: true };
	}
</script>

{#snippet control(
	card: SessionCard,
	command: CommandRequest['command'],
	icon: IconName,
	label: string,
	extra?: Partial<CommandRequest>
)}
	{@const able = commandAvailable(card, command)}
	<button
		type="button"
		class="inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-xs font-medium focus-visible:outline-2 focus-visible:outline-gold {able
			? 'border-white/15 text-neutral-100 hover:border-gold hover:text-gold'
			: 'cursor-not-allowed border-white/5 text-neutral-500'}"
		disabled={!able || busy[card.session_id]}
		title={able ? label : unsupported(card)}
		aria-label={able ? label : `${label}: ${unsupported(card)}`}
		data-command={command}
		onclick={() => run(card, { command, session_id: card.session_id, ...(extra ?? {}) })}
	>
		<Icon name={icon} class="size-3.5" />{label}
	</button>
{/snippet}

{#snippet sessionCard(card: SessionCard)}
	{@const what = doing(card)}
	{@const state = playState(card)}
	{@const pct = progress(card.position_seconds, card.duration_seconds)}
	<li
		class="rounded-xl border border-white/10 bg-black/20 p-3"
		data-session={card.session_id}
		data-testid="session-card"
	>
		<div class="flex items-start gap-3">
			<Avatar
				username={card.username}
				url={avatarUrl(card.user_id, card.avatar_version, token)}
				class="size-10 text-base"
				online={card.online}
			/>
			<div class="min-w-0 flex-1">
				<p class="flex flex-wrap items-center gap-x-2 text-sm">
					<span class="font-semibold text-white">{card.username}</span>
					<span class="inline-flex items-center gap-1 text-neutral-400">
						<Icon
							name={appIcon(card.app, card.platform)}
							class="size-3.5"
						/>{card.app}{card.app_version ? ` ${card.app_version}` : ''}
					</span>
				</p>
				<p class="truncate text-xs text-neutral-500">
					{card.device_name ?? card.platform}
					· {card.ip_short ?? (card.ip_local ? t('dashboard.online.local_network') : '—')}
				</p>
			</div>
			{#if card.image && card.kind}
				<img
					src={avatarSrc(withWidth(card.image, 342), token) ?? ''}
					alt=""
					class="h-14 w-10 shrink-0 rounded object-cover"
					loading="lazy"
					onerror={(e) => ((e.currentTarget as HTMLImageElement).style.visibility = 'hidden')}
				/>
			{/if}
		</div>
		<p class="mt-2 flex items-center gap-1.5 text-sm text-neutral-200" data-testid="doing">
			<Icon name={kindIcon(card.kind)} class="size-4 shrink-0 text-gold" />
			<span class="truncate">{t(what.key, what.params)}</span>
			{#if state !== 'idle'}
				<span
					class="ml-auto shrink-0 rounded-full px-2 py-0.5 text-xs {state === 'paused'
						? 'bg-white/10 text-neutral-300'
						: 'bg-gold/15 text-gold'}"
					data-testid="play-state"
				>
					{t(`dashboard.online.state.${state}`)}
				</span>
			{/if}
		</p>
		{#if pct !== null}
			<div class="mt-2 flex items-center gap-2 text-xs text-neutral-400">
				<span class="tabular-nums">{clock(card.position_seconds)}</span>
				<div
					class="h-1.5 flex-1 overflow-hidden rounded-full bg-white/10"
					role="progressbar"
					aria-valuenow={Math.round(pct)}
					aria-valuemin={0}
					aria-valuemax={100}
				>
					<div class="h-full rounded-full bg-gold" style:width="{pct}%"></div>
				</div>
				<span class="tabular-nums">{clock(card.duration_seconds)}</span>
			</div>
		{/if}
		{#if card.play_method}
			<p class="mt-1 text-xs text-neutral-500">
				{t(`dashboard.online.method.${card.play_method}`)}{card.transcode_reasons?.length
					? ` (${card.transcode_reasons.join(', ')})`
					: ''}{card.bitrate_kbps
					? ` · ${(card.bitrate_kbps / 1000).toFixed(1)} Mb/s`
					: ''}{card.source_height ? ` · ${card.source_height}p` : ''}
			</p>
		{/if}
		{#if card.online}
			<div class="mt-3 flex flex-wrap gap-1.5">
				{#if state === 'paused'}
					{@render control(card, 'resume', 'play', t('dashboard.remote.resume'))}
				{:else}
					{@render control(card, 'pause', 'pause', t('dashboard.remote.pause'))}
				{/if}
				{@render control(card, 'stop', 'stop', t('dashboard.remote.stop'))}
				{@render control(card, 'seek', 'rewind', t('dashboard.remote.back30'), { seconds: -30 })}
				{@render control(card, 'seek', 'forward', t('dashboard.remote.forward30'), { seconds: 30 })}
				{@render control(card, 'goto_home', 'home', t('dashboard.remote.goto_home'), {
					note: t('dashboard.remote.goto_home_note')
				})}
				<button
					type="button"
					class="inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-xs font-medium {card.connected &&
					card.commands.includes('message')
						? 'border-white/15 text-neutral-100 hover:border-gold hover:text-gold'
						: 'border-white/5 text-neutral-400'}"
					title={card.commands.includes('message') ? '' : t('dashboard.remote.message_waits')}
					onclick={() => (messageTarget = { label: card.username, session_id: card.session_id })}
					data-command="message"
				>
					<Icon name="message" class="size-3.5" />{t('dashboard.remote.message')}
				</button>
				{@render control(card, 'reload', 'refresh', t('dashboard.remote.reload'))}
				<button
					type="button"
					class="inline-flex items-center gap-1.5 rounded-lg border border-red-500/30 px-2.5 py-1.5 text-xs text-red-300 hover:border-red-400"
					onclick={() =>
						(confirm = {
							title: t('dashboard.remote.sign_out'),
							text: t('dashboard.remote.sign_out_confirm', { user: card.username }),
							run: async () => {
								await signOutSession(token, card.session_id);
								poll.retry();
							}
						})}
				>
					<Icon name="logout" class="size-3.5" />{t('dashboard.remote.sign_out')}
				</button>
				{#if card.device_id}
					<button
						type="button"
						class="inline-flex items-center gap-1.5 rounded-lg border border-red-500/30 px-2.5 py-1.5 text-xs text-red-300 hover:border-red-400"
						onclick={() =>
							(confirm = {
								title: t('dashboard.remote.block'),
								text: t('dashboard.remote.block_confirm', { device: card.device_name ?? card.app }),
								run: async () => {
									await blockDevice(token, card.device_id!);
									poll.retry();
								}
							})}
					>
						<Icon name="lock" class="size-3.5" />{t('dashboard.remote.block')}
					</button>
				{/if}
			</div>
			{#if answers[card.session_id]}
				<p
					class="mt-2 text-xs {answers[card.session_id].tone === 'ok'
						? 'text-emerald-300'
						: 'text-amber-300'}"
					role="status"
					data-testid="answer"
				>
					{answers[card.session_id].text}
				</p>
			{/if}
		{:else}
			<p class="mt-2 text-xs text-neutral-500">
				{t('dashboard.online.last_seen', { time: new Date(card.last_seen_at).toLocaleString() })}
			</p>
		{/if}
	</li>
{/snippet}

<Tile
	id="online"
	title={t('dashboard.online.title')}
	icon="users"
	loading={poll.loading && !data}
	error={poll.error}
	onretry={() => poll.retry()}
	{collapsed}
	{ontoggle}
	badge={data
		? t('dashboard.online.counts', {
				online: data.online,
				watching: data.watching,
				transcoding: data.transcoding
			})
		: null}
	class="xl:col-span-2"
>
	{#snippet actions()}
		<button
			type="button"
			class="inline-flex items-center gap-1.5 rounded-lg border border-white/15 px-2.5 py-1.5 text-xs text-neutral-200 hover:border-gold hover:text-gold"
			onclick={messageAll}
		>
			<Icon name="message" class="size-3.5" />{t('dashboard.message.to_all')}
		</button>
	{/snippet}
	<div class="mb-3 flex flex-wrap items-center gap-2">
		<label class="relative min-w-0 flex-1">
			<span class="sr-only">{t('dashboard.online.search')}</span>
			<Icon
				name="search"
				class="pointer-events-none absolute top-2.5 left-2.5 size-4 text-neutral-500"
			/>
			<input
				type="search"
				class="w-full rounded-lg border border-white/10 bg-black/30 py-2 pr-3 pl-8 text-sm text-white placeholder:text-neutral-500 focus:border-gold focus:outline-none"
				placeholder={t('dashboard.online.search')}
				bind:value={query}
			/>
		</label>
		{#if data?.anonymized}
			<span class="text-xs text-neutral-400">{t('dashboard.online.anonymized')}</span>
		{/if}
	</div>
	{#if broadcastResult}
		<p class="mb-2 text-xs text-emerald-300" role="status">{broadcastResult}</p>
	{/if}
	{#if online.length === 0}
		<p class="py-4 text-sm text-neutral-400">{t('dashboard.online.nobody')}</p>
	{:else}
		<ul class="grid gap-3 md:grid-cols-2">
			{#each online as card (card.session_id)}
				{@render sessionCard(card)}
			{/each}
		</ul>
	{/if}
	{#if recent.length > 0}
		<button
			type="button"
			class="mt-4 inline-flex items-center gap-1 text-sm text-neutral-300 hover:text-gold"
			aria-expanded={showRecent}
			onclick={() => (showRecent = !showRecent)}
		>
			<Icon name={showRecent ? 'chevron_up' : 'chevron_down'} class="size-4" />
			{t('dashboard.online.recent', { n: recent.length })}
		</button>
		{#if showRecent}
			<ul class="mt-2 grid gap-3 md:grid-cols-2">
				{#each recent as card (card.session_id)}
					{@render sessionCard(card)}
				{/each}
			</ul>
		{/if}
	{/if}
</Tile>

{#if messageTarget}
	<MessageModal
		target={messageTarget}
		onclose={() => (messageTarget = null)}
		onsend={sendMessage}
	/>
{/if}

{#if confirm}
	{@const c = confirm}
	<Modal title={c.title} size="sm" onclose={() => (confirm = null)}>
		<p class="text-sm text-neutral-200">{c.text}</p>
		{#snippet footer()}
			<div class="flex justify-end gap-2">
				<button
					type="button"
					class="rounded-lg px-4 py-2 text-neutral-300 hover:text-white"
					onclick={() => (confirm = null)}>{t('dashboard.cancel')}</button
				>
				<button
					type="button"
					class="rounded-lg bg-red-600 px-4 py-2 font-semibold text-white hover:bg-red-500"
					onclick={async () => {
						try {
							await c.run();
						} finally {
							confirm = null;
						}
					}}>{t('dashboard.confirm')}</button
				>
			</div>
		{/snippet}
	</Modal>
{/if}
