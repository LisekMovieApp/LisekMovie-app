<!--
  Faza 50: "Dane z wtyczek" in the metadata editor. Read only, collapsed,
  loaded when it is first opened: what the plugins delivered beyond the
  fields LisekMovie shows, by plugin, with the day it was fetched. The
  payload is shown as text, never as markup.
-->
<script lang="ts">
	import { t, getLocale } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import {
		byProvider,
		fetchExternalMetadata,
		KNOWN_KINDS,
		type ExternalMetadataEntry
	} from '$lib/admin/externalMetadata';

	let { itemId }: { itemId: string } = $props();

	let entries = $state<ExternalMetadataEntry[] | null>(null);
	let loading = $state(false);
	let failed = $state(false);
	const groups = $derived(byProvider(entries ?? []));

	async function load() {
		const token = getSessionCookieClientSide();
		if (!token || loading || entries) return;
		loading = true;
		failed = false;
		try {
			entries = await fetchExternalMetadata(token, itemId);
		} catch {
			failed = true;
		} finally {
			loading = false;
		}
	}

	const kindLabel = (kind: string) =>
		KNOWN_KINDS.includes(kind) ? t(`admin.external.kinds.${kind}`) : kind;
	const day = (value: string) => new Date(value).toLocaleDateString(getLocale());
</script>

<details
	class="mt-4 rounded-md border border-white/10 bg-black/20 p-3"
	ontoggle={(event) => {
		if ((event.currentTarget as HTMLDetailsElement).open) void load();
	}}
>
	<summary class="cursor-pointer text-sm font-medium text-neutral-200">
		{t('admin.external.title')}
	</summary>
	<p class="mt-2 text-xs text-neutral-400">{t('admin.external.hint')}</p>
	{#if loading}
		<p class="mt-2 text-sm text-neutral-400">{t('admin.editor_loading')}</p>
	{:else if failed}
		<p role="alert" class="mt-2 text-sm text-red-400">{t('admin.load_failed')}</p>
	{:else if entries && entries.length === 0}
		<p class="mt-2 text-sm text-neutral-400">{t('admin.external.empty')}</p>
	{/if}
	{#each groups as group (group.provider)}
		<section class="mt-3" aria-label={group.name}>
			<h4 class="text-xs font-semibold tracking-wide text-neutral-400 uppercase">{group.name}</h4>
			{#each group.entries as entry (entry.kind + entry.locale)}
				<details class="mt-1.5 rounded bg-black/30 px-2 py-1.5">
					<summary class="cursor-pointer text-sm text-neutral-200">
						{kindLabel(entry.kind)}
						<span class="text-xs text-neutral-500">
							· {entry.locale} · {t('admin.external.fetched', { date: day(entry.fetched_at) })}
						</span>
					</summary>
					<pre
						class="mt-1.5 max-h-64 overflow-auto text-xs break-words whitespace-pre-wrap text-neutral-300">{JSON.stringify(
							entry.payload,
							null,
							2
						)}</pre>
				</details>
			{/each}
		</section>
	{/each}
</details>
