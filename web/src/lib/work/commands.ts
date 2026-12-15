import type {
	ProjectCommand,
	ProjectCommandRequest,
	WorkbenchAgent,
	WorkbenchKind,
	WorkbenchSession
} from '#lib/api/types';
import { isReady, isStarting } from './session';
import { kindLabel } from './terminals';

export const NAME_MAX = 60;
export const SHELL_MAX = 1000;
export const INSTRUCTION_MAX = 4000;

const AGENTS: WorkbenchAgent[] = ['claude', 'copilot'];
const AGENT_ROWS = 4;
const MAX_ROWS = 8;

export type CommandForm = 'shell' | 'agent';

export interface CommandDraft {
	form: CommandForm;
	agent: WorkbenchAgent;
	shell: string;
	instruction: string;
	name: string;
}

type Key = Pick<KeyboardEvent, 'key' | 'shiftKey' | 'ctrlKey' | 'metaKey' | 'isComposing'>;

export function commandName(text: string): string {
	const line = text.trim().split('\n')[0].replaceAll('\t', ' ');
	return Array.from(line).slice(0, NAME_MAX).join('').trim();
}

export function commandAgents(kinds: WorkbenchKind[] | null): WorkbenchAgent[] {
	if (kinds === null) return AGENTS;
	return kinds.flatMap(({ kind }) => (kind === 'shell' ? [] : [kind]));
}

export function blankDraft(agents: WorkbenchAgent[]): CommandDraft {
	return { form: 'shell', agent: agents[0] ?? AGENTS[0], shell: '', instruction: '', name: '' };
}

export function draftOf(command: ProjectCommand, agents: WorkbenchAgent[]): CommandDraft {
	const draft = blankDraft(agents);
	const name = command.name === commandName(command.text) ? '' : command.name;
	return command.kind === 'shell'
		? { ...draft, shell: command.text, name }
		: { ...draft, form: 'agent', agent: command.kind, instruction: command.text, name };
}

export function draftText(draft: CommandDraft): string {
	return draft.form === 'shell' ? draft.shell : draft.instruction;
}

export function canSave(draft: CommandDraft): boolean {
	return draftText(draft).trim() !== '';
}

export function requestOf(draft: CommandDraft): ProjectCommandRequest {
	return {
		kind: draft.form === 'shell' ? 'shell' : draft.agent,
		text: draftText(draft),
		name: draft.name
	};
}

export function commandTitle(command: ProjectCommand): string {
	return command.kind === 'shell' ? command.text : `${kindLabel(command.kind)}: ${command.text}`;
}

export function runHint(session: WorkbenchSession | null): string | null {
	if (isReady(session)) return null;
	return isStarting(session) ? 'The worker is starting' : 'Start the worker to run this';
}

export function savesOn(form: CommandForm, event: Key): boolean {
	if (event.key !== 'Enter' || event.isComposing) return false;
	if (event.ctrlKey || event.metaKey) return true;
	return form === 'shell' && !event.shiftKey;
}

export function textRows(form: CommandForm, text: string): number {
	const least = form === 'shell' ? 1 : AGENT_ROWS;
	return Math.min(MAX_ROWS, Math.max(least, text.split('\n').length));
}
