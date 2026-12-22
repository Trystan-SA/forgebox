import type { Factory, RecordKind, UnitRecord } from '#lib/api/types';
import { lineName, stateLabel } from '#lib/work/units';

const KIND_LABELS: Record<RecordKind, string> = {
	opened: 'Opened',
	received: 'Received',
	sent: 'Sent',
	taken: 'Taken out',
	moved: 'Moved',
	state: 'State',
	thought: 'Thinking',
	output: 'Output',
	action: 'Action',
	result: 'Result',
	failed: 'Failed'
};

const RAW: RecordKind[] = ['thought', 'output', 'failed', 'action', 'result'];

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
