import type { Diagnosis, Factory, Unit, UnitAttachment, UnitRecord, UnitRun, Usage } from '#lib/api/types';
import { diagnosisReport } from '#lib/work/doctor';
import { sizeLabel } from '#lib/work/form';
import { detail, kindLabel } from '#lib/work/journal';
import { costLabel, durationLabel, runStatusLabel } from '#lib/work/run';
import { lineName, stateLabel } from '#lib/work/units';

export interface ExportSource {
	unit: Unit;
	factories: Factory[];
	runs: UnitRun[];
	records: UnitRecord[];
	attachments: UnitAttachment[];
	diagnoses: Diagnosis[];
	exportedAt: string;
}

const NAME_LENGTH = 60;

function oneLine(text: string): string {
	return text.replace(/\s+/g, ' ').trim();
}

function block(text: string): string {
	const longest = Math.max(2, ...(text.match(/`+/g) ?? []).map((ticks) => ticks.length));
	const fence = '`'.repeat(longest + 1);
	return `${fence}\n${text}\n${fence}`;
}

function fields(entries: [string, string][]): string {
	return entries
		.filter(([, value]) => value)
		.map(([name, value]) => `- ${name}: ${oneLine(value)}`)
		.join('\n');
}

function tokens(usage: Usage): string {
	return `${usage.input_tokens} input, ${usage.output_tokens} output, ${usage.cache_read_tokens} cache read, ${usage.cache_write_tokens} cache write`;
}

function runSection(run: UnitRun, number: number, exportedAt: string): string[] {
	return [
		`### ${run.started_at} · Run ${number} · ${oneLine(run.line_name)} · ${runStatusLabel(run.status)}`,
		fields([
			['Run', run.id],
			['Model', run.model],
			['Ended', run.ended_at ?? ''],
			['Duration', durationLabel(run, Date.parse(exportedAt))],
			['Turns', String(run.turns)],
			['Tool calls', String(run.tool_calls)],
			['Tokens', tokens(run)],
			['Context', `${run.context_tokens} of ${run.context_window || 'Unknown'}`],
			['Cost', costLabel(run) ?? 'Unknown']
		]),
		...(run.error ? [block(run.error)] : [])
	];
}

function recordSection(record: UnitRecord, factories: Factory[]): string[] {
	const head = [record.at, kindLabel(record.kind), detail(record, factories), record.actor]
		.filter(Boolean)
		.map(oneLine)
		.join(' · ');
	return [
		`### ${head}`,
		...(record.usage ? [fields([['Tokens', tokens(record.usage)]])] : []),
		...(record.text ? [block(record.text)] : [])
	];
}

function timeline({ runs, records, factories, exportedAt }: ExportSource): string[] {
	const events = [
		...records.map((record) => ({
			at: Date.parse(record.at),
			lines: recordSection(record, factories)
		})),
		...runs.map((run, index) => ({
			at: Date.parse(run.started_at),
			lines: runSection(run, index + 1, exportedAt)
		}))
	];
	if (events.length === 0) return ['Nothing was recorded for this unit.'];
	return events.sort((a, b) => a.at - b.at).flatMap((event) => event.lines);
}

export function exportReport(source: ExportSource): string {
	const { unit, factories, attachments, exportedAt } = source;
	const factory = factories.find((f) => f.id === unit.factory_id);
	const images = attachments.map((a) => `- ${oneLine(a.name)} (${sizeLabel(a.size)})`);
	const parts = [
		`# ${oneLine(unit.title)}`,
		fields([
			['Unit', unit.id],
			['Factory', factory?.name ?? ''],
			['Line', lineName(factories, unit.factory_id, unit.line_id)],
			['State', stateLabel(unit.state)],
			['Branch', unit.branch],
			['Exported', exportedAt]
		]),
		...(unit.reason ? ['## Reason', block(unit.reason)] : []),
		...(unit.request ? ['## Request', block(unit.request)] : []),
		'## Timeline',
		...timeline(source),
		...diagnosisReport(source.diagnoses),
		...(images.length > 0 ? ['## Images', images.join('\n')] : [])
	];
	return `${parts.join('\n\n')}\n`;
}

export function exportName(unit: Unit): string {
	const slug = unit.title
		.normalize('NFKD')
		.replace(/\p{M}/gu, '')
		.toLowerCase()
		.replace(/[^a-z0-9]+/g, '-')
		.replace(/^-+/, '')
		.slice(0, NAME_LENGTH)
		.replace(/-+$/, '');
	return `${slug || 'unit'}-${unit.id.slice(0, 8)}.md`;
}
