import type { UserRole } from '#lib/api/types';
import { canAddProject } from './projects';

export type TabKey =
	| 'general'
	| 'projects'
	| 'github'
	| 'team'
	| 'channels'
	| 'providers'
	| 'vm'
	| 'observability'
	| 'token-usage'
	| 'audit';

export interface Tab {
	key: TabKey;
	label: string;
}

export function tabsFor(role: UserRole | null | undefined): Tab[] {
	const tabs: Tab[] = [
		{ key: 'general', label: 'General' },
		{ key: 'projects', label: 'Projects' },
		{ key: 'github', label: 'GitHub' },
		{ key: 'team', label: 'Team' },
		{ key: 'channels', label: 'Channels' },
		{ key: 'providers', label: 'Providers' },
		{ key: 'vm', label: 'VM' },
		{ key: 'observability', label: 'Observability' },
		{ key: 'token-usage', label: 'Token Usage' },
		{ key: 'audit', label: 'Audit Log' }
	];
	return canAddProject(role)
		? tabs
		: tabs.filter((tab) => tab.key !== 'projects' && tab.key !== 'github');
}

export function tabFromQuery(value: string | null, role: UserRole | null | undefined): TabKey {
	return tabsFor(role).find((tab) => tab.key === value)?.key ?? 'general';
}
