import type { UserRole } from '#lib/api/types';
import { canAddProject } from './projects';

export interface GitHubState {
	loaded: boolean;
	error: string | null;
	connections: number;
}

export type GitHubNotice = 'connect' | 'not-loaded' | null;

export function githubNotice(role: UserRole | null | undefined, state: GitHubState): GitHubNotice {
	if (!canAddProject(role)) return null;
	if (state.error) return 'not-loaded';
	return state.loaded && state.connections === 0 ? 'connect' : null;
}
