import { getClaudeSignIn } from '#lib/api/client';
import { failureMessage } from '#lib/work/errors';
import type { ClaudeState } from '#lib/work/claude';

export const CLAUDE_NOT_CHECKED = 'Claude sign-in not checked';

export const claudeStore = $state<ClaudeState & { loading: boolean }>({
	signedIn: null,
	error: null,
	loading: false
});

export const claudeDialog = $state({ open: false });

export async function refreshClaude(): Promise<void> {
	if (claudeStore.loading) return;
	claudeStore.loading = true;
	try {
		claudeStore.signedIn = (await getClaudeSignIn()).signed_in;
		claudeStore.error = null;
	} catch (err) {
		claudeStore.error = failureMessage(CLAUDE_NOT_CHECKED, err);
	} finally {
		claudeStore.loading = false;
	}
}
