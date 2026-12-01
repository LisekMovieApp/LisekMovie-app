<!--
  Faza 30 — finds a slot source (a library, series, film, collection or
  saved filter) by name and hands the choice back.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import { searchSources, type SourceHit } from '../api';

	let { token, onpick, label = t('tv_admin.wizard_source') }: { token: string; onpick: (hit: SourceHit) => void; label?: string } = $props();

	let query = $state('');
	let hits = $state<SourceHit[]>([]);
	let searching = $state(false);
	let timer: ReturnType<typeof setTimeout> | undefined;

	function onInput() {
		clearTimeout(timer);
		if (query.trim().length < 2) {
			hits = [];
			return;
		}
		timer = setTimeout(async () => {
			searching = true;
			try {
				hits = await searchSources(token, query.trim());
			} catch {
				hits = [];
			} finally {
				searching = false;
			}
		}, 250);
	}
</script>

<label class="flex flex-col gap-1 text-sm text-neutral-300">
	{label}
	<input type="search" class="rounded-md border border-neutral-700 bg-black px-3 py-2 text-sm text-neutral-100 focus:border-gold" bind:value={query} oninput={onInput} placeholder={t('tv_admin.search_placeholder')} />
</label>
{#if searching}
	<p class="mt-2 text-xs text-neutral-500">{t('tv_admin.searching')}</p>
{:else if hits.length > 0}
	<ul class="mt-2 max-h-56 overflow-y-auto rounded-md ring-1 ring-white/10">
		{#each hits as hit (hit.kind + hit.id)}
			<li>
				<button type="button" class="flex w-full items-center gap-3 px-3 py-2 text-left text-sm hover:bg-white/5" onclick={() => onpick(hit)}>
					<span class="rounded bg-white/10 px-2 py-0.5 text-xs text-neutral-300">{t(`tv_admin.kind.${hit.kind}`)}</span>
					<span class="min-w-0 flex-1 truncate text-neutral-100">{hit.title}</span>
				</button>
			</li>
		{/each}
	</ul>
{:else if query.trim().length >= 2}
	<p class="mt-2 text-xs text-neutral-500">{t('tv_admin.no_hits')}</p>
{/if}
