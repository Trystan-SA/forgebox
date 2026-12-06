import { redirect } from '@sveltejs/kit';

export function load({ url }) {
	const target = new URLSearchParams(url.search);
	target.set('tab', 'projects');
	redirect(307, `/settings?${target.toString()}`);
}
