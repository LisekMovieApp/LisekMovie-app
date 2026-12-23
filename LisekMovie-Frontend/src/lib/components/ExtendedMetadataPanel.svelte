<!--
  Faza 50: "Pobieraj rozszerzone metadane" on the plugins tab. Only the
  kinds that cost a request of their own are listed; everything that comes
  along with the usual requests is always kept.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import {
		fetchExtendedCategories,
		KNOWN_KINDS,
		saveExtendedCategories,
		type ExtendedCategory
	} from '$lib/admin/externalMetadata';
	import Icon from './Icon.svelte';

	let categories = $state<ExtendedCategory[]>([]);
	let loading = $state(true);
	let failed = $state(false);
	let saving = $state(false);
	let saveFailed = $state(false);

	onMount(async () => {
		const token = getSessionCookieClientSide();
		if (!token) return;
		try {
			categories = await fetchExtendedCategories(token);
		} catch {
			failed = true;
		} finally {
			loading = false;
		}
	});

	async function toggle(kind: string, on: boolean) {
		const token = getSessionCookieClientSide();
		if (!token) return;
		saving = true;
		saveFailed = false;
		const kinds = categories.filter((c) => (c.kind === kind ? on : c.enabled)).map((c) => c.kind);
		try {
			categories = await saveExtendedCategories(token, kinds);
		} catch {
			saveFailed = true;
			categories = categories.map((c) => ({ ...c }));
		} finally {
			saving = false;
		}
	}
</script>

<section
	class="mt-8 rounded-lg border border-white/10 bg-surface/60 p-4"
	aria-labelledby="extended-metadata-title"
>
	<h2 id="extended-metadata-title" class="font-medium text-neutral-100">
		{t('admin.external.settings_title')}
	</h2>
	<p class="mt-1 text-xs text-neutral-400">{t('admin.external.settings_hint')}</p>
	{#if loading}
		<p class="mt-3 text-sm text-neutral-400">{t('admin.loading')}</p>
	{:else if failed}
		<p class="mt-3 text-sm text-red-400">{t('admin.load_failed')}</p>
	{:else}
		<p class="mt-2 flex items-start gap-2 text-xs text-amber-300">
			<Icon name="alert" class="mt-px size-4 shrink-0" />{t('admin.external.settings_warning')}
		</p>
		<ul class="mt-3 flex flex-col gap-2">
			{#each categories as category (category.kind)}
				<li>
					<label class="flex items-center gap-2 text-sm text-neutral-200">
						<input
							type="checkbox"
							checked={category.enabled}
							disabled={saving}
							onchange={(event) => toggle(category.kind, event.currentTarget.checked)}
							class="size-4 rounded border-neutral-600 bg-black text-gold accent-gold"
						/>
						{KNOWN_KINDS.includes(category.kind)
							? t(`admin.external.kinds.${category.kind}`)
							: category.kind}
						<span class="text-xs text-neutral-500">{category.providers.join(', ')}</span>
					</label>
				</li>
			{/each}
		</ul>
		{#if saveFailed}
			<p role="alert" class="mt-2 text-sm text-red-400">{t('admin.save_failed')}</p>
		{/if}
	{/if}
</section>
