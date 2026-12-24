<!--
  Faza 51 — the files of a film or episode that has several (1080p and 4K, a
  director's cut): which one Play opens. Nothing is shown for an item with
  one file. An administrator can make a version an item of its own again.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import { formatBytes } from '$lib/files/api';
	import {
		fetchVersions,
		healthErrorKey,
		resolutionLabel,
		splitVersion,
		type MediaVersion
	} from './api';

	let {
		itemId,
		token,
		admin = false,
		onpick
	}: {
		itemId: string;
		token: string;
		admin?: boolean;
		/** The file to play; the main one is the item itself. */
		onpick: (id: string) => void;
	} = $props();

	let versions = $state<MediaVersion[]>([]);
	let picked = $state('');
	let message = $state('');
	let busy = $state(false);

	$effect(() => {
		const id = itemId;
		let alive = true;
		versions = [];
		picked = '';
		message = '';
		fetchVersions(token, id)
			.then((found) => alive && (versions = found))
			.catch(() => {
				// An extra: the page plays the main file without it.
			});
		return () => {
			alive = false;
		};
	});

	const name = (v: MediaVersion) =>
		[v.label, resolutionLabel(v.height), v.codec?.toUpperCase(), v.size ? formatBytes(v.size) : '']
			.filter(Boolean)
			.join(' · ') || v.file_name;

	function pick(v: MediaVersion) {
		picked = v.id;
		onpick(v.id);
	}

	async function split(v: MediaVersion) {
		busy = true;
		try {
			await splitVersion(token, v.id);
			versions = await fetchVersions(token, itemId);
			picked = '';
			onpick(itemId);
			message = t('library_health.versions.split_done');
		} catch (e) {
			message = t(healthErrorKey(e));
		} finally {
			busy = false;
		}
	}
</script>

{#if versions.length > 1}
	<fieldset class="mb-4 max-w-2xl" data-testid="versions">
		<legend class="text-sm text-neutral-300">{t('library_health.versions.title')}</legend>
		<div class="mt-1.5 flex flex-col gap-1.5">
			{#each versions as v (v.id)}
				<div class="flex items-center gap-2">
					<label
						class="flex min-w-0 flex-1 cursor-pointer items-center gap-2 rounded-md border px-3 py-2 text-sm {(picked ||
							versions[0].id) === v.id
							? 'border-gold/70 bg-gold/10 text-neutral-100'
							: 'border-white/10 text-neutral-300 hover:border-white/30'}"
						title={v.file_name}
					>
						<input
							type="radio"
							name="version-{itemId}"
							class="accent-gold"
							checked={(picked || versions[0].id) === v.id}
							onchange={() => pick(v)}
						/>
						<span class="min-w-0 truncate">{name(v)}</span>
						{#if v.main}<span class="shrink-0 text-xs text-neutral-400">
								{t('library_health.versions.main')}
							</span>{/if}
					</label>
					{#if admin && !v.main}
						<button
							type="button"
							class="shrink-0 rounded-md border border-white/15 px-2 py-1.5 text-xs text-neutral-300 hover:border-gold hover:text-gold disabled:opacity-50"
							disabled={busy}
							title={t('library_health.versions.split_hint')}
							onclick={() => split(v)}
							data-testid="split-version"
						>
							{t('library_health.versions.split')}
						</button>
					{/if}
				</div>
			{/each}
		</div>
	</fieldset>
{/if}
{#if message}<p role="status" class="mb-3 text-sm text-gold">{message}</p>{/if}
