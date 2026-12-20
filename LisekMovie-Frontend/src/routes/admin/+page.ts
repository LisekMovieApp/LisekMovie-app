// Faza 43: /admin opens the main panel ("Panel główny").
import { redirect } from '@sveltejs/kit';
import type { PageLoad } from './$types';

export const load: PageLoad = () => {
	redirect(307, '/admin/dashboard');
};
