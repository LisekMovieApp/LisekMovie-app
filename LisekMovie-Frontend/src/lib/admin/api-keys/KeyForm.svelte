<!--
  Faza 52 — making a key, or changing the scopes and limits of one (the key
  itself stays the same and is never shown again). A preset ticks a set of
  scopes; every scope says what it opens. Limits that a scope cannot honour
  are refused here with the reason, as on the server.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Modal from '$lib/components/Modal.svelte';
	import CatalogueFilter from '$lib/admin/CatalogueFilter.svelte';
	import type { Library } from '$lib/admin/libraries';
	import {
		DEFAULT_LIMITS,
		KEY_SCOPES,
		PRESETS,
		broadReasons,
		conflict,
		createApiKey,
		dayOf,
		endOfDay,
		keyErrorKey,
		parseAddresses,
		updateApiKey,
		validKeyName,
		type ApiKey,
		type KeyLimits,
		type NewApiKey
	} from '$lib/admin/apiKeys';

	let {
		token,
		libraries,
		existing = null,
		onclose,
		oncreated,
		onsaved
	}: {
		token: string;
		libraries: Library[];
		existing?: ApiKey | null;
		onclose: () => void;
		oncreated: (key: NewApiKey) => void;
		onsaved: () => void;
	} = $props();

	// The form is made for one key and closed with it.
	// svelte-ignore state_referenced_locally
	const start: KeyLimits = existing?.limits ?? DEFAULT_LIMITS;
	// svelte-ignore state_referenced_locally
	let name = $state(existing?.name ?? '');
	// svelte-ignore state_referenced_locally
	let scopes = $state<string[]>([...(existing?.scopes ?? PRESETS.bot)]);
	// svelte-ignore state_referenced_locally
	let preset = $state(existing ? 'custom' : 'bot');
	let chosen = $state<string[] | null>(start.libraries ? [...start.libraries] : null);
	let maxAge = $state<number | null>(start.max_age_rating);
	let blockUnrated = $state(start.max_age_rating === null ? true : start.block_unrated);
	let addresses = $state((start.allowed_ips ?? []).join('\n'));
	let expires = $state(dayOf(start.expires_at));
	let limited = $state(start.rate_limit !== null);
	let rate = $state(start.rate_limit ?? 60);
	let showPaths = $state(start.show_paths);
	let showAuthors = $state(start.show_report_authors);
	let busy = $state(false);
	let error = $state<string | null>(null);
	let touched = $state(false);

	const limits = $derived<KeyLimits>({
		libraries: chosen,
		max_age_rating: maxAge,
		block_unrated: blockUnrated,
		allowed_ips: parseAddresses(addresses),
		// An unchanged day keeps the exact moment it was saved with.
		expires_at: expires === dayOf(start.expires_at) ? start.expires_at : endOfDay(expires),
		rate_limit: limited ? rate : null,
		show_paths: showPaths,
		show_report_authors: showAuthors
	});
	const clash = $derived(conflict(scopes, limits));
	const broad = $derived(broadReasons(scopes, limits));

	function pick(which: string) {
		preset = which;
		scopes = [...PRESETS[which]];
		touched = true;
	}

	function toggle(scope: string, on: boolean) {
		scopes = on ? [...scopes, scope] : scopes.filter((s) => s !== scope);
		preset = 'custom';
	}

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (busy) return;
		error = !validKeyName(name) ? 'api_keys.error.invalid_key_name' : scopes.length === 0 ? 'api_keys.error.invalid_key_scopes' : clash;
		if (error) return;
		busy = true;
		try {
			if (existing) {
				await updateApiKey(token, existing.id, name.trim(), scopes, limits);
				onsaved();
			} else {
				oncreated(await createApiKey(token, name.trim(), scopes, limits));
			}
		} catch (e) {
			error = keyErrorKey(e);
		} finally {
			busy = false;
		}
	}

	const field = 'rounded-md border border-neutral-700 bg-black px-3 py-2 text-neutral-100 focus:border-gold';
</script>

<Modal
	title={existing ? t('api_keys.edit_title', { name: existing.name }) : t('api_keys.create_title')}
	size="lg"
	dirty={touched}
	{busy}
	{onclose}
	onsubmit={save}
>
	<div class="flex flex-col gap-5" oninput={() => (touched = true)}>
		<label class="flex flex-col gap-1 text-sm text-neutral-300">
			<span class="font-medium text-neutral-100">{t('api_keys.name_label')}</span>
			<input type="text" bind:value={name} maxlength="100" placeholder={t('api_keys.name_placeholder')} class={field} />
		</label>

		{#if !existing}
			<div role="group" aria-label={t('api_keys.presets')} class="flex flex-wrap gap-2">
				{#each Object.keys(PRESETS) as which (which)}
					<button
						type="button"
						aria-pressed={preset === which}
						class="rounded-md border px-3 py-1.5 text-sm transition-colors {preset === which
							? 'border-gold bg-gold/10 text-gold'
							: 'border-neutral-700 text-neutral-200 hover:border-gold-dim'}"
						onclick={() => pick(which)}>{t(`api_keys.preset.${which}`)}</button
					>
				{/each}
			</div>
		{/if}

		<fieldset class="flex flex-col gap-2 text-sm text-neutral-300">
			<legend class="mb-1 font-medium text-neutral-100">{t('api_keys.scopes_label')}</legend>
			{#each KEY_SCOPES as scope (scope)}
				<label class="flex items-start gap-2">
					<input type="checkbox" class="mt-1" checked={scopes.includes(scope)} onchange={(e) => toggle(scope, e.currentTarget.checked)} />
					<span>
						{t(`api_keys.scope.${scope}`)} <code class="text-xs text-neutral-500">{scope}</code>
						<span class="block text-xs text-neutral-400">{t(`api_keys.scope_hint.${scope}`)}</span>
					</span>
				</label>
			{/each}
		</fieldset>

		<div class="rounded-lg border border-white/10 p-4">
			<h3 class="mb-3 text-sm font-semibold text-neutral-100">{t('api_keys.limits_title')}</h3>
			<CatalogueFilter {libraries} bind:chosen bind:maxAge bind:blockUnrated />
			<div class="mt-4 grid gap-4 sm:grid-cols-2">
				<label class="flex flex-col gap-1 text-sm text-neutral-300">
					<span class="font-medium text-neutral-100">{t('api_keys.expires_label')}</span>
					<input type="date" bind:value={expires} class={field} />
					<span class="text-xs text-neutral-500">{t('api_keys.expires_hint')}</span>
				</label>
				<div class="flex flex-col gap-1 text-sm text-neutral-300">
					<label class="flex items-center gap-2 font-medium text-neutral-100">
						<input type="checkbox" bind:checked={limited} />{t('api_keys.rate_label')}
					</label>
					<input type="number" min="1" max="6000" disabled={!limited} bind:value={rate} aria-label={t('api_keys.rate_label')} class="{field} disabled:opacity-50" />
				</div>
			</div>
			<label class="mt-4 flex flex-col gap-1 text-sm text-neutral-300">
				<span class="font-medium text-neutral-100">{t('api_keys.addresses_label')}</span>
				<textarea bind:value={addresses} rows="2" placeholder="192.168.1.10&#10;10.0.0.0/8" class="{field} font-mono text-xs"></textarea>
				<span class="text-xs text-neutral-500">{t('api_keys.addresses_hint')}</span>
			</label>
			<label class="mt-4 flex items-start gap-2 text-sm text-neutral-300">
				<input type="checkbox" class="mt-1" bind:checked={showPaths} />
				<span>{t('api_keys.show_paths')}<span class="block text-xs text-neutral-500">{t('api_keys.show_paths_hint')}</span></span>
			</label>
			<label class="mt-2 flex items-start gap-2 text-sm text-neutral-300">
				<input type="checkbox" class="mt-1" bind:checked={showAuthors} />
				<span>{t('api_keys.show_authors')}<span class="block text-xs text-neutral-500">{t('api_keys.show_authors_hint')}</span></span>
			</label>
		</div>

		{#if broad.length > 0}
			<div role="note" class="rounded-lg border border-amber-400/40 bg-amber-400/10 p-3 text-sm text-amber-200">
				<p class="font-medium">{t('api_keys.broad.title')}</p>
				<ul class="mt-1 list-inside list-disc">
					{#each broad as reason (reason)}<li>{t(reason)}</li>{/each}
				</ul>
			</div>
		{/if}
		{#if error ?? clash}<p role="alert" class="text-sm text-red-400">{t(error ?? clash ?? '')}</p>{/if}
	</div>
	{#snippet footer()}
		<!-- Not `disabled` while saving: the focus would leave the dialog and Esc stop working. -->
		<div class="flex justify-end gap-2">
			<button type="button" class="rounded-md border border-neutral-700 px-4 py-2 text-sm text-neutral-200 hover:border-gold-dim" disabled={busy} onclick={onclose}>{t('admin.cancel')}</button>
			<button type="submit" class="rounded-md bg-gold px-4 py-2 text-sm font-medium text-black hover:bg-gold-dim aria-disabled:opacity-50" aria-disabled={busy}>
				{existing ? t('admin.save') : busy ? t('api_keys.creating') : t('api_keys.create')}
			</button>
		</div>
	{/snippet}
</Modal>
