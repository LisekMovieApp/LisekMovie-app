<!--
  Account menu in the navbar's top-right corner (Faza 19).

  Faza 36: the avatar "opens" into one card. The avatar never moves: the
  card grows from it (a clip-path circle around the avatar widening into
  the card's rectangle, plus a fade), its top row is the avatar's own row
  — "Signed in as …" and the role to the left of it — and the entries
  fall in below with a short stagger: Profile settings, About, the
  browser-notification switch for this device (with its HTTPS note),
  installing the app, the Admin Panel (administrators only), and Log out
  at the very bottom. The card wears the scrolled header's surface (dark,
  blurred, thin border), so it reads as the header extended, not as a
  separate bubble. Closing plays the same in reverse, faster.

  Opened by the avatar (a button with `aria-haspopup="menu"`), the entries
  are a `role="menu"` with arrow keys, Home and End; Esc closes and gives
  the focus back to the avatar; a click outside, Tab out, choosing an
  entry or navigating closes it. Reduced motion: a short fade only.

  The card stays in the page while closed (hidden from everyone), so the
  notification socket inside it keeps running.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import BrowserNotifications from './BrowserNotifications.svelte';
	import Avatar from './Avatar.svelte';
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import { buildAuthHeader, clearSessionCookie, getSessionCookieClientSide } from '$lib/auth';
	import { install, promptInstall } from '$lib/pwa/install.svelte';
	import Icon from './Icon.svelte';

	interface Props {
		username: string;
		isAdmin: boolean;
		avatarUrl?: string | null;
	}

	let { username, isAdmin, avatarUrl = null }: Props = $props();

	let open = $state(false);
	let loggingOut = $state(false);
	let iosHelp = $state(false);
	let rootEl: HTMLDivElement | undefined = $state();
	let triggerEl: HTMLButtonElement | undefined = $state();
	let listEl: HTMLDivElement | undefined = $state();
	const menuId = `account-menu-${Math.random().toString(36).slice(2, 8)}`;

	const ITEM =
		'menu-item flex w-full items-center gap-3 rounded-lg px-3 py-2 text-left text-sm text-neutral-200 transition-colors hover:bg-white/10 hover:text-white focus-visible:bg-white/10 focus-visible:outline-none disabled:cursor-not-allowed disabled:opacity-50';

	function items(): HTMLElement[] {
		return listEl
			? [...listEl.querySelectorAll<HTMLElement>('[role^="menuitem"]:not([disabled])')]
			: [];
	}

	async function openMenu(focus: 'first' | 'last' | 'none' = 'first') {
		open = true;
		await tick();
		const list = items();
		if (focus === 'first') list[0]?.focus();
		else if (focus === 'last') list.at(-1)?.focus();
	}

	function close(focusTrigger = false) {
		if (!open) return;
		open = false;
		if (focusTrigger) triggerEl?.focus();
	}

	function toggleOpen() {
		if (open) close();
		else void openMenu('none');
	}

	function onTriggerKey(event: KeyboardEvent) {
		if (event.key === 'ArrowDown' || event.key === 'Enter' || event.key === ' ') {
			event.preventDefault();
			void openMenu('first');
		} else if (event.key === 'ArrowUp') {
			event.preventDefault();
			void openMenu('last');
		}
	}

	function onMenuKey(event: KeyboardEvent) {
		const list = items();
		const index = list.indexOf(document.activeElement as HTMLElement);
		let next: HTMLElement | undefined;
		if (event.key === 'ArrowDown') next = list[(index + 1) % list.length];
		else if (event.key === 'ArrowUp') next = list[(index - 1 + list.length) % list.length];
		else if (event.key === 'Home') next = list[0];
		else if (event.key === 'End') next = list.at(-1);
		else if (event.key === 'Tab') close();
		if (next) {
			event.preventDefault();
			next.focus();
		}
	}

	function handleWindowClick(event: MouseEvent) {
		if (open && rootEl && !rootEl.contains(event.target as Node)) close();
	}

	function handleKey(event: KeyboardEvent) {
		if (open && event.key === 'Escape') {
			event.preventDefault();
			close(true);
		}
	}

	$effect(() => {
		// Any navigation (a menu link) closes the menu.
		void page.url.pathname;
		open = false;
	});

	async function handleLogout() {
		loggingOut = true;
		const token = getSessionCookieClientSide();

		if (token) {
			try {
				await fetch('/api/auth/logout', { method: 'POST', headers: buildAuthHeader(token) });
			} catch {
				// The session is cleared client-side regardless — a failed logout
				// call just means the (now-abandoned) server session outlives the
				// cookie until its own 30-day expiry, not that the user stays
				// signed in on this browser.
			}
		}

		clearSessionCookie();
		await goto(resolve('/login'), { invalidateAll: true });
	}
</script>

<svelte:window onclick={handleWindowClick} onkeydown={handleKey} />

<div class="relative" bind:this={rootEl}>
	<button
		type="button"
		bind:this={triggerEl}
		aria-label={t('nav.account_menu')}
		aria-haspopup="menu"
		aria-expanded={open}
		aria-controls={menuId}
		onclick={toggleOpen}
		onkeydown={onTriggerKey}
		class="relative z-[52] flex rounded-full ring-2 transition-[box-shadow,--tw-ring-color] duration-200 hover:ring-gold/70 focus-visible:ring-gold {open
			? 'ring-gold/80'
			: 'ring-transparent'}"
	>
		<Avatar {username} url={avatarUrl} class="size-9 text-sm" />
	</button>

	<div
		class="account-card absolute -top-2 -right-2 z-[51] flex w-72 max-w-[calc(100vw-1rem)] flex-col overflow-hidden rounded-2xl border border-white/10 bg-black/85 shadow-[0_18px_40px_rgb(0_0_0/0.55)] backdrop-blur-md"
		data-state={open ? 'open' : 'closed'}
		aria-hidden={!open}
		inert={!open}
		data-testid="account-card"
	>
		<!-- The avatar's own row: who and which role, left of the avatar (which stays the header's button). -->
		<div
			class="menu-head flex h-[3.25rem] items-center bg-gradient-to-br from-gold/[0.07] to-transparent pr-14 pl-4"
		>
			<div class="min-w-0">
				<p class="truncate text-sm text-neutral-300">
					{t('profile.menu.signed_in_as')}
					<strong class="font-semibold text-white">{username}</strong>
				</p>
				<p class="mt-0.5 flex items-center gap-1 text-xs font-light text-neutral-400">
					{#if isAdmin}<Icon name="shield" class="size-3.5 text-gold" />{/if}
					{t('profile.menu.role', {
						role: isAdmin ? t('accounts.administrator') : t('accounts.user')
					})}
				</p>
			</div>
		</div>

		<div
			id={menuId}
			role="menu"
			tabindex="-1"
			aria-label={t('nav.account_menu')}
			bind:this={listEl}
			onkeydown={onMenuKey}
			class="max-h-[calc(100dvh-6rem)] overflow-y-auto overscroll-contain border-t border-white/10"
		>
			<div class="flex flex-col gap-0.5 p-2">
				<a
					href={resolve('/settings/profile')}
					role="menuitem"
					class={ITEM}
					style:--i={0}
					onclick={() => close()}
				>
					<Icon name="settings" class="size-4.5 shrink-0 text-neutral-400" />
					{t('profile.menu.settings')}
				</a>
				<a
					href={resolve('/about')}
					role="menuitem"
					class={ITEM}
					style:--i={1}
					onclick={() => close()}
				>
					<Icon name="info" class="size-4.5 shrink-0 text-neutral-400" />
					{t('profile.menu.about')}
				</a>
				<div class="menu-item" style:--i={2}>
					{#key page.data.user?.id}<BrowserNotifications
							userId={page.data.user?.id ?? username}
						/>{/key}
				</div>
				{#if install.available}
					<button
						type="button"
						role="menuitem"
						onclick={() => (close(), promptInstall())}
						class={ITEM}
						style:--i={3}
					>
						<Icon name="download" class="size-4.5 shrink-0 text-gold" />
						{t('pwa.install')}
					</button>
				{:else if install.ios}
					<button
						type="button"
						role="menuitem"
						onclick={() => (iosHelp = !iosHelp)}
						aria-expanded={iosHelp}
						class={ITEM}
						style:--i={3}
					>
						<Icon name="download" class="size-4.5 shrink-0 text-gold" />
						{t('pwa.install_ios')}
					</button>
					{#if iosHelp}<p class="px-3 pb-1 pl-10.5 text-xs text-neutral-400">
							{t('pwa.install_ios_hint')}
						</p>{/if}
				{/if}
				{#if isAdmin}
					<a
						href={resolve('/admin/dashboard')}
						role="menuitem"
						class={ITEM}
						style:--i={4}
						onclick={() => close()}
					>
						<Icon name="shield" class="size-4.5 shrink-0 text-neutral-400" />
						{t('nav.admin_panel')}
					</a>
				{/if}
			</div>

			<div class="border-t border-white/10 p-2">
				<button
					type="button"
					role="menuitem"
					disabled={loggingOut}
					onclick={handleLogout}
					style:--i={5}
					class="{ITEM} text-red-300 hover:bg-red-500/10 hover:text-red-200 focus-visible:bg-red-500/10"
				>
					<Icon name="logout" class="size-4.5 shrink-0" />
					{loggingOut ? t('auth.logging_out') : t('auth.log_out')}
				</button>
			</div>
		</div>
	</div>
</div>

<style>
	/* Grows out of the avatar: a circle around it (top right, 26 px in)
	   widens to the whole card. Only clip-path, opacity and transform move. */
	.account-card {
		transform-origin: top right;
		clip-path: circle(1.4rem at calc(100% - 1.625rem) 1.625rem);
		opacity: 0;
		visibility: hidden;
		transition:
			clip-path 150ms cubic-bezier(0.4, 0, 1, 1),
			opacity 150ms ease-in,
			visibility 0s linear 150ms;
	}
	.account-card[data-state='open'] {
		clip-path: circle(150% at calc(100% - 1.625rem) 1.625rem);
		opacity: 1;
		visibility: visible;
		transition:
			clip-path 260ms cubic-bezier(0.2, 0.8, 0.2, 1),
			opacity 180ms ease-out,
			visibility 0s;
	}
	.account-card :global(.menu-item),
	.account-card .menu-head {
		opacity: 0;
		transform: translateY(-4px);
		transition:
			opacity 120ms ease-in,
			transform 120ms ease-in;
	}
	.account-card[data-state='open'] :global(.menu-item),
	.account-card[data-state='open'] .menu-head {
		opacity: 1;
		transform: none;
		transition:
			opacity 200ms ease-out calc(60ms + var(--i, 0) * 28ms),
			transform 220ms ease-out calc(60ms + var(--i, 0) * 28ms);
	}
	@media (prefers-reduced-motion: reduce) {
		.account-card,
		.account-card[data-state='open'] {
			clip-path: none;
			transition:
				opacity 120ms linear,
				visibility 0s linear 120ms;
		}
		.account-card[data-state='open'] {
			transition: opacity 120ms linear;
		}
		.account-card :global(.menu-item),
		.account-card .menu-head,
		.account-card[data-state='open'] :global(.menu-item),
		.account-card[data-state='open'] .menu-head {
			transform: none;
			transition: none;
			opacity: 1;
		}
	}
</style>
