<!--
  Faza 46 — an item's file status on its detail page: "Niedostępne" (the
  file is missing: playing is off, the reason in plain words) and
  "Zreuploadowano" (with "before, after": resolution, size, codec).
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import { fetchFileStatus, formatBytes, type ItemFileStatus } from './api';

	let {
		itemId,
		token,
		missing = $bindable(false)
	}: { itemId: string; token: string; missing?: boolean } = $props();
	let status = $state<ItemFileStatus | null>(null);

	$effect(() => {
		const id = itemId;
		status = null;
		if (!token) return;
		// Faza 49 (BUG-002): never read `itemId` in the answer. The page may
		// have let go of its item by then, and the getter behind the prop throws.
		let alive = true;
		fetchFileStatus(token, id)
			.then((s) => {
				if (!alive) return;
				status = s;
				missing = s.state === 'missing';
			})
			.catch(() => {
				// No status means "not known": never block playback on it.
				if (alive) missing = false;
			});
		return () => {
			alive = false;
		};
	});

	interface Snap {
		size?: number | null;
		height?: number | null;
		video_codec?: string | null;
		duration?: number | null;
	}
	const change = $derived(
		status?.reupload_change as { before?: Snap; after?: Snap } | null | undefined
	);
	const pairs = $derived.by(() => {
		const b = change?.before ?? {};
		const a = change?.after ?? {};
		const out: { label: string; before: string; after: string }[] = [];
		if (b.height && a.height && b.height !== a.height)
			out.push({
				label: t('files.change.resolution'),
				before: `${b.height}p`,
				after: `${a.height}p`
			});
		if (b.size && a.size && b.size !== a.size)
			out.push({
				label: t('files.change.size'),
				before: formatBytes(b.size),
				after: formatBytes(a.size)
			});
		if (b.video_codec && a.video_codec && b.video_codec !== a.video_codec)
			out.push({ label: t('files.change.codec'), before: b.video_codec, after: a.video_codec });
		return out;
	});
</script>

{#if status && missing}
	<p
		class="mt-3 flex items-start gap-2 rounded-lg bg-amber-500/10 px-3 py-2 text-sm text-amber-200 ring-1 ring-amber-400/30"
		role="status"
		data-testid="file-missing"
	>
		<Icon name="file_x" class="mt-0.5 size-4 shrink-0" />
		<span
			><span class="font-semibold">{t('files.chip.missing')}</span> · {t(
				'files.missing_note'
			)}</span
		>
	</p>
{:else if status?.reuploaded_at}
	<div
		class="mt-3 inline-flex flex-wrap items-center gap-x-3 gap-y-1 rounded-lg bg-emerald-500/10 px-3 py-2 text-sm text-emerald-200 ring-1 ring-emerald-400/30"
		data-testid="file-reuploaded"
	>
		<span class="flex items-center gap-2 font-semibold"
			><Icon name="upload" class="size-4" />{t('files.chip.reuploaded')}</span
		>
		<span class="text-xs text-emerald-100/80"
			>{new Date(status.reuploaded_at).toLocaleDateString()}</span
		>
		{#each pairs as p (p.label)}
			<span class="text-xs text-emerald-100" data-testid="reupload-change"
				>{t('files.change.pair', p)}</span
			>
		{/each}
	</div>
{/if}
