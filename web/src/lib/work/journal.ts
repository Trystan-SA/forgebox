import type { Factory, RecordKind, UnitRecord, Usage } from '#lib/api/types';
import { tokensLabel } from '#lib/work/run';
import { lineName, stateLabel } from '#lib/work/units';

const KIND_LABELS: Record<RecordKind, string> = {
	opened: 'Opened',
	received: 'Received',
	sent: 'Sent',
	taken: 'Taken out',
	moved: 'Moved',
	state: 'State',
	prompt: 'Prompt',
	setup: 'Setup',
	thought: 'Thinking',
	output: 'Output',
	action: 'Action',
	result: 'Result',
	failed: 'Failed'
};

const RAW: RecordKind[] = ['prompt', 'setup', 'thought', 'output', 'failed', 'action', 'result'];

export function kindLabel(kind: RecordKind): string {
	return KIND_LABELS[kind];
}

export function isRaw(kind: RecordKind): boolean {
	return RAW.includes(kind);
}

export function detail(record: UnitRecord, factories: Factory[]): string {
	const line = lineName(factories, record.factory_id, record.line_id);
	switch (record.kind) {
		case 'moved': {
			const from = lineName(factories, record.factory_id, record.from_line_id);
			return from && line ? `${from} → ${line}` : line;
		}
		case 'state':
		case 'failed':
		case 'taken': {
			const from = stateLabel(record.from_state);
			const to = stateLabel(record.to_state);
			return from && to ? `${from} → ${to}` : from || to;
		}
		default:
			return line === record.actor ? '' : line;
	}
}

export function formatAt(iso: string, timeZone?: string): string {
	const date = new Date(iso);
	if (Number.isNaN(date.getTime())) return iso;
	const parts = new Intl.DateTimeFormat('en-CA', {
		timeZone,
		year: 'numeric',
		month: '2-digit',
		day: '2-digit',
		hour: '2-digit',
		minute: '2-digit',
		second: '2-digit',
		hourCycle: 'h23'
	}).formatToParts(date);
	const part = (type: string) => parts.find((p) => p.type === type)?.value ?? '';
	return `${part('year')}-${part('month')}-${part('day')} ${part('hour')}:${part('minute')}:${part('second')}`;
}

export function elapsed(from: string, to: string): string {
	const ms = Math.max(0, new Date(to).getTime() - new Date(from).getTime());
	if (Number.isNaN(ms)) return '';
	if (ms < 1000) return `+${ms} ms`;
	const seconds = Math.floor(ms / 1000);
	if (seconds < 60) return `+${seconds} s`;
	const minutes = Math.floor(seconds / 60);
	if (minutes < 60) return `+${minutes} min ${seconds % 60} s`;
	return `+${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

const LARGE_LINES = 6;
const LARGE_CHARS = 400;
const AGENT: RecordKind[] = ['prompt', 'setup', 'thought', 'output', 'action', 'result'];

export interface Action {
	tool: string;
	target: string;
	result: string | null;
	ended: string | null;
	outcome: string;
	failed: boolean;
}

export interface Row {
	record: UnitRecord;
	day: string;
	time: string;
	who: string;
	took: string;
	tokens: { label: string; detail: string } | null;
	action: Action | null;
}

export function isLarge(text: string): boolean {
	return text.length > LARGE_CHARS || text.split('\n').length > LARGE_LINES;
}

const ALWAYS_FOLDED: RecordKind[] = ['result', 'prompt', 'setup'];

export function isFolded(kind: RecordKind, text: string): boolean {
	return ALWAYS_FOLDED.includes(kind) || isLarge(text);
}

export function preview(text: string): string {
	return text.split('\n').find((line) => line.trim()) ?? '';
}

function actionOf(text: string): Action {
	const cut = text.indexOf(': ');
	const tool = cut < 0 ? text : text.slice(0, cut);
	const target = cut < 0 ? '' : text.slice(cut + 2);
	return { tool, target, result: null, ended: null, outcome: '', failed: false };
}

function answered(action: Action, result: string, at: string): Action {
	const failed = result.startsWith('Error:');
	const count = result.trimEnd() ? result.trimEnd().split('\n').length : 0;
	const outcome = failed ? 'Failed' : `${count} ${count === 1 ? 'line' : 'lines'}`;
	return { ...action, result, ended: at, outcome, failed };
}

const TIMED: RecordKind[] = ['thought', 'output', 'setup'];

function tokensOf(usage: Usage | null): Row['tokens'] {
	if (!usage) return null;
	const { input_tokens, output_tokens, cache_read_tokens, cache_write_tokens } = usage;
	const total = input_tokens + output_tokens + cache_read_tokens + cache_write_tokens;
	return {
		label: `${tokensLabel(total)} tokens`,
		detail: `${input_tokens} input, ${output_tokens} output, ${cache_read_tokens} cache read, ${cache_write_tokens} cache write`
	};
}

export function rows(records: UnitRecord[], factories: Factory[], timeZone?: string): Row[] {
	const out: Row[] = [];
	let waiting = 0;
	let day = '';
	let who = '';
	let before = '';
	for (const record of records) {
		const since = before;
		before = record.at;
		const last = out.at(-1);
		if (record.kind === 'result') {
			const joins = waiting === 1 && last?.record.kind === 'action' && last.action?.result === null;
			waiting = Math.max(0, waiting - 1);
			if (joins && last?.action) {
				last.action = answered(last.action, record.text, record.at);
				continue;
			}
		} else if (record.kind === 'action') {
			waiting += 1;
		} else {
			waiting = 0;
		}
		const [date, time = ''] = formatAt(record.at, timeZone).split(' ');
		const here = [detail(record, factories), record.actor].filter(Boolean).join(' · ');
		out.push({
			record,
			day: date === day ? '' : date,
			time,
			who: AGENT.includes(record.kind) && here === who ? '' : here,
			took: since && TIMED.includes(record.kind) ? spent(since, record.at) : '',
			tokens: tokensOf(record.usage),
			action: record.kind === 'action' ? actionOf(record.text) : null
		});
		day = date;
		who = here;
	}
	return out;
}

export function spent(from: string, to: string | number): string {
	const seconds = Math.floor((new Date(to).getTime() - new Date(from).getTime()) / 1000);
	if (!(seconds >= 1)) return '';
	if (seconds < 60) return `${seconds} s`;
	const minutes = Math.floor(seconds / 60);
	if (minutes < 60) return `${minutes} min ${seconds % 60} s`;
	return `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

export function waiting(items: Row[], index: number): boolean {
	const action = items[index]?.action;
	return !!action && action.result === null && items.slice(index).every((row) => row.action);
}

export function thinkingSince(items: Row[]): string | null {
	const last = items.at(-1);
	if (!last || waiting(items, items.length - 1)) return null;
	return last.action?.ended ?? last.record.at;
}

export function ofLatestRun(records: UnitRecord[], since: string | null) {
	const cut = since ? records.findIndex((r) => Date.parse(r.at) >= Date.parse(since)) : 0;
	const at = cut < 0 ? records.length : cut;
	return { previous: records.slice(0, at), latest: records.slice(at) };
}
