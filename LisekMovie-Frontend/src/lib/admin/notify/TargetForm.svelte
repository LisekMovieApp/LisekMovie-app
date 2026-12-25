<!--
  Faza 52 — a target of messages: which service and how to reach it, which
  events, what of the catalogue, when, and in what words (with a preview of
  every type of event). Addresses, tokens and keys are typed, never shown:
  an empty field of an existing target keeps what is saved.
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import { getLocale, t } from '$lib/i18n';
	import Modal from '$lib/components/Modal.svelte';
	import CatalogueFilter from '$lib/admin/CatalogueFilter.svelte';
	import type { Library } from '$lib/admin/libraries';
	import {
		EVENT_TYPES,
		NotifyError,
		SERVICES,
		VARIABLES,
		administrative,
		fetchPreview,
		formOf,
		formProblem,
		requestOf,
		saveTarget,
		type Preview,
		type SavedTarget,
		type Target
	} from './api';

	/** Addresses and names that are the same in every language. */
	const EXAMPLE = { api: 'https://api.telegram.org', header: 'Authorization' };

	let {
		token,
		libraries,
		existing = null,
		publicUrl,
		onclose,
		onsaved
	}: {
		token: string;
		libraries: Library[];
		existing?: Target | null;
		/** Links to titles need the server's address. */
		publicUrl: string | null;
		onclose: () => void;
		onsaved: (saved: SavedTarget) => void;
	} = $props();

	// The form is made for one target and closed with it.
	let form = $state(untrack(() => formOf(existing, getLocale())));
	let busy = $state(false);
	let touched = $state(false);
	let error = $state<string | null>(null);
	let shown = $state<string>('media.added');
	let preview = $state<Preview | null>(null);
	let previewError = $state<string | null>(null);

	const saved = $derived(existing !== null && existing.service === form.service);
	const pictures = $derived(form.service === 'discord' || form.service === 'telegram');
	const push = $derived(form.service === 'ntfy' || form.service === 'gotify');
	const types = $derived(EVENT_TYPES.filter((e) => form.administrative || !administrative(e)));

	// The preview follows what is typed, a moment later.
	$effect(() => {
		const body = { event: shown, language: form.language, template: form.templates[shown] ?? '', emoji: form.emoji, show_paths: form.showPaths };
		let current = true;
		const timer = setTimeout(async () => {
			try {
				const p = await fetchPreview(token, body);
				if (current) [preview, previewError] = [p, null];
			} catch (e) {
				if (current) previewError = (e instanceof NotifyError && e.text(getLocale())) || t('notify.failed');
			}
		}, 250);
		return () => {
			current = false;
			clearTimeout(timer);
		};
	});

	function toggle(type: string, on: boolean) {
		form.events = on ? [...form.events, type] : form.events.filter((e) => e !== type);
	}

	function insert(variable: string) {
		form.templates[shown] = `${form.templates[shown] ?? ''}{${variable}}`;
		touched = true;
	}

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (busy) return;
		const problem = formProblem(form, existing);
		error = problem && t(problem);
		if (problem) return;
		busy = true;
		try {
			onsaved(await saveTarget(token, existing?.id ?? null, requestOf(form)));
		} catch (e) {
			error = (e instanceof NotifyError && e.text(getLocale())) || t('notify.failed');
		} finally {
			busy = false;
		}
	}

	const field = 'w-full rounded-md border border-neutral-700 bg-black px-3 py-2 text-neutral-100 focus:border-gold';
	const label = 'flex flex-col gap-1 text-sm text-neutral-300';
	const title = 'font-medium text-neutral-100';
	const check = 'flex items-start gap-2 text-sm text-neutral-300';
	const keep = $derived(saved ? t('notify.form.keep') : '');
</script>

<Modal title={existing ? t('notify.form.edit', { name: existing.name }) : t('notify.form.new')} size="xl" dirty={touched} {busy} {onclose} onsubmit={save}>
	<div class="flex flex-col gap-6" oninput={() => (touched = true)} onchange={() => (touched = true)}>
		<div role="group" aria-label={t('notify.form.service')} class="flex flex-wrap gap-2">
			{#each SERVICES as s (s)}
				<button
					type="button"
					aria-pressed={form.service === s}
					class="rounded-md border px-3 py-1.5 text-sm transition-colors {form.service === s ? 'border-gold bg-gold/10 text-gold' : 'border-neutral-700 text-neutral-200 hover:border-gold-dim'}"
					onclick={() => (form.service = s)}>{t(`notify.service.${s}`)}</button
				>
			{/each}
		</div>
		<p class="-mt-3 text-xs text-neutral-400">{t(`notify.service_hint.${form.service}`)}</p>

		<div class="grid gap-4 sm:grid-cols-2">
			<label class={label}><span class={title}>{t('notify.form.name')}</span><input class={field} maxlength="100" bind:value={form.name} /></label>
			<label class={label}>
				<span class={title}>{t('notify.form.language')}</span>
				<select class={field} bind:value={form.language}><option value="pl">{t('notify.form.polish')}</option><option value="en">{t('notify.form.english')}</option></select>
			</label>
			{#if form.service === 'telegram'}
				<label class={label}>
					<span class={title}>{t('notify.form.bot_token')}</span>
					<input class="{field} font-mono text-xs" type="password" autocomplete="off" placeholder={keep || '123456789:AA…'} bind:value={form.token} />
				</label>
				<label class={label}><span class={title}>{t('notify.form.chat')}</span><input class="{field} font-mono text-xs" placeholder="-1001234567890" bind:value={form.chatId} /></label>
				<label class={label}><span class={title}>{t('notify.form.thread')}</span><input class={field} inputmode="numeric" bind:value={form.threadId} /></label>
				<label class={label}><span class={title}>{t('notify.form.api_base')}</span><input class="{field} font-mono text-xs" placeholder={EXAMPLE.api} bind:value={form.apiBase} /></label>
			{:else}
				<label class="{label} sm:col-span-2">
					<span class={title}>{t(`notify.form.address_${push ? 'server' : 'webhook'}`)}</span>
					<input
						class="{field} font-mono text-xs"
						type="password"
						autocomplete="off"
						placeholder={saved ? `${existing?.address} · ${keep}` : t(`notify.form.address_example.${form.service}`)}
						bind:value={form.url}
					/>
				</label>
			{/if}
			{#if form.service === 'ntfy'}
				<label class={label}><span class={title}>{t('notify.form.topic')}</span><input class="{field} font-mono text-xs" type="password" autocomplete="off" placeholder={keep} bind:value={form.topic} /></label>
			{/if}
			{#if push}
				<label class={label}>
					<span class={title}>{t(form.service === 'ntfy' ? 'notify.form.access_token' : 'notify.form.app_token')}</span>
					<input class="{field} font-mono text-xs" type="password" autocomplete="off" placeholder={existing?.has_token ? keep : ''} bind:value={form.token} />
				</label>
				<label class={label}><span class={title}>{t('notify.form.priority')}</span><input class={field} inputmode="numeric" placeholder={form.service === 'ntfy' ? '1–5' : '0–10'} bind:value={form.priority} /></label>
			{/if}
		</div>

		{#if form.service === 'webhook'}
			<details class="rounded-lg border border-white/10 p-4" open={form.headers.length > 0 || form.body !== ''}>
				<summary class="cursor-pointer text-sm font-semibold text-neutral-100">{t('notify.form.webhook_more')}</summary>
				<p class="mt-3 text-sm {title}">{t('notify.form.headers')}</p>
				<p class="text-xs text-neutral-500">{t('notify.form.headers_hint')}</p>
				{#each form.headers as h, i (i)}
					<div class="mt-2 flex flex-wrap gap-2">
						<input class="{field} min-w-32 flex-1 font-mono text-xs sm:w-auto" aria-label={t('notify.form.header_name')} placeholder={EXAMPLE.header} bind:value={h.name} />
						<input class="{field} min-w-32 flex-2 font-mono text-xs sm:w-auto" type="password" autocomplete="off" aria-label={t('notify.form.header_value')} placeholder={existing?.header_names.includes(h.name) ? keep : 'Bearer …'} bind:value={h.value} />
						<button type="button" class="rounded-md border border-neutral-700 px-3 text-sm text-neutral-200 hover:border-red-400" onclick={() => (form.headers = form.headers.filter((_, n) => n !== i))}>{t('notify.remove')}</button>
					</div>
				{/each}
				<button type="button" class="mt-2 text-sm text-gold hover:underline" onclick={() => (form.headers = [...form.headers, { name: '', value: '' }])}>{t('notify.form.header_add')}</button>
				<label class="{label} mt-4">
					<span class={title}>{t('notify.form.body')}</span>
					<textarea class="{field} font-mono text-xs" rows="4" placeholder={'{"chatId": "…", "text": "{text}"}'} bind:value={form.body}></textarea>
					<span class="text-xs text-neutral-500">{t('notify.form.body_hint')}</span>
				</label>
				{#if existing?.has_signing_key && saved}
					<label class="{check} mt-4"><input type="checkbox" class="mt-1" bind:checked={form.newSigningKey} /><span>{t('notify.form.new_key')}<span class="block text-xs text-neutral-500">{t('notify.form.new_key_hint')}</span></span></label>
				{/if}
			</details>
		{/if}

		<fieldset class="flex flex-col gap-2">
			<legend class="mb-1 text-sm {title}">{t('notify.form.events')}</legend>
			<div class="grid gap-1.5 sm:grid-cols-2">
				{#each types as type (type)}
					<label class={check}><input type="checkbox" class="mt-1" checked={form.events.includes(type)} onchange={(e) => toggle(type, e.currentTarget.checked)} />{t(`notify.event.${type}`)}</label>
				{/each}
			</div>
			<label class="{check} mt-2"><input type="checkbox" class="mt-1" bind:checked={form.administrative} /><span>{t('notify.form.administrative')}<span class="block text-xs text-neutral-500">{t('notify.form.administrative_hint')}</span></span></label>
		</fieldset>

		<div class="grid gap-6 md:grid-cols-2">
			<div class="rounded-lg border border-white/10 p-4">
				<h3 class="mb-3 text-sm font-semibold text-neutral-100">{t('notify.form.visible')}</h3>
				<CatalogueFilter {libraries} bind:chosen={form.libraries} bind:maxAge={form.maxAge} bind:blockUnrated={form.blockUnrated} />
				<label class="{check} mt-4"><input type="checkbox" class="mt-1" bind:checked={form.showPaths} /><span>{t('api_keys.show_paths')}<span class="block text-xs text-neutral-500">{t('notify.form.paths_hint')}</span></span></label>
			</div>
			<div class="rounded-lg border border-white/10 p-4">
				<h3 class="mb-3 text-sm font-semibold text-neutral-100">{t('notify.form.when')}</h3>
				<label class={check}><input type="radio" name="when" checked={!form.digest} onchange={() => (form.digest = false)} />{t('notify.form.live')}</label>
				{#if !form.digest}
					<div class="mt-2 ml-6 grid gap-3 sm:grid-cols-2">
						<label class={label}>{t('notify.form.window')}<input class={field} type="number" min="0" max="1440" bind:value={form.windowMinutes} /></label>
						<label class={label}>{t('notify.form.list_over')}<input class={field} type="number" min="1" max="100" bind:value={form.listOver} /></label>
					</div>
				{/if}
				<label class="{check} mt-3"><input type="radio" name="when" checked={form.digest} onchange={() => (form.digest = true)} />{t('notify.form.digest')}</label>
				{#if form.digest}
					<label class="{label} mt-2 ml-6">{t('notify.form.digest_time')}<input class={field} type="time" bind:value={form.digestTime} /></label>
				{/if}
				<h3 class="mt-5 mb-3 text-sm font-semibold text-neutral-100">{t('notify.form.look')}</h3>
				<div class="flex flex-col gap-2">
					{#if form.service === 'discord'}
						<label class={label}>{t('notify.form.style')}<select class={field} bind:value={form.style}><option value="embed">{t('notify.form.style_embed')}</option><option value="text">{t('notify.form.style_text')}</option></select></label>
					{/if}
					{#if pictures}<label class={check}><input type="checkbox" class="mt-1" bind:checked={form.poster} />{t('notify.form.poster')}</label>{/if}
					{#if form.service !== 'webhook' || form.body}<label class={check}><input type="checkbox" class="mt-1" bind:checked={form.emoji} />{t('notify.form.emoji')}</label>{/if}
					{#if pictures}<label class={check}><input type="checkbox" class="mt-1" bind:checked={form.silent} />{t('notify.form.silent')}</label>{/if}
					{#if form.service !== 'webhook' && form.service !== 'slack'}
						<label class="{check} {publicUrl ? '' : 'opacity-60'}"><input type="checkbox" class="mt-1" disabled={!publicUrl} bind:checked={form.link} /><span>{t('notify.form.link')}{#if !publicUrl}<span class="block text-xs text-neutral-500">{t('notify.form.link_hint')}</span>{/if}</span></label>
					{/if}
				</div>
			</div>
		</div>

		<div class="rounded-lg border border-white/10 p-4">
			<h3 class="text-sm font-semibold text-neutral-100">{t('notify.form.template')}</h3>
			<p class="mt-1 text-xs text-neutral-500">{t('notify.form.template_hint')}</p>
			<div class="mt-3 grid gap-4 md:grid-cols-2">
				<div class="flex flex-col gap-2">
					<select class={field} aria-label={t('notify.form.template_type')} bind:value={shown}>
						{#each types as type (type)}<option value={type}>{t(`notify.event.${type}`)}{form.templates[type]?.trim() ? ' *' : ''}</option>{/each}
					</select>
					<textarea class="{field} font-mono text-xs" rows="4" maxlength="1000" aria-label={t('notify.form.template')} value={form.templates[shown] ?? ''} oninput={(e) => (form.templates[shown] = e.currentTarget.value)}></textarea>
					<div class="flex flex-wrap gap-1">
						{#each VARIABLES[form.language] as v, i (v)}
							{#if preview?.variables[VARIABLES.en[i]]}
								<button type="button" class="rounded bg-white/10 px-1.5 py-0.5 font-mono text-xs text-neutral-200 hover:bg-gold/20" onclick={() => insert(v)}>{`{${v}}`}</button>
							{/if}
						{/each}
					</div>
				</div>
				<div class="min-w-0 rounded-md border-l-4 bg-black/40 p-3 text-sm" style="border-color: {preview?.color ?? '#d4af37'}" aria-live="polite" data-testid="preview">
					{#if previewError}
						<p class="text-red-300">{previewError}</p>
					{:else if preview}
						<p class="font-semibold break-words text-neutral-100">{preview.first_line}</p>
						{#each preview.fields as f (f.label)}<p class="text-xs break-words text-neutral-300"><span class="text-neutral-500">{f.label}:</span> {f.value}</p>{/each}
						<p class="mt-1 text-xs break-words whitespace-pre-line text-neutral-300">{preview.text}</p>
					{/if}
				</div>
			</div>
		</div>

		<label class={check}><input type="checkbox" class="mt-1" bind:checked={form.enabled} />{t('notify.form.enabled')}</label>
		{#if error}<p role="alert" class="text-sm text-red-400">{error}</p>{/if}
	</div>
	{#snippet footer()}
		<!-- Not `disabled` while saving: the focus would leave the dialog and Esc stop working. -->
		<div class="flex justify-end gap-2">
			<button type="button" class="rounded-md border border-neutral-700 px-4 py-2 text-sm text-neutral-200 hover:border-gold-dim" disabled={busy} onclick={onclose}>{t('admin.cancel')}</button>
			<button type="submit" class="rounded-md bg-gold px-4 py-2 text-sm font-medium text-black hover:bg-gold-dim aria-disabled:opacity-50" aria-disabled={busy}>{t('admin.save')}</button>
		</div>
	{/snippet}
</Modal>
