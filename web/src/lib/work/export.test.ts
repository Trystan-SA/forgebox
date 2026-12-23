import { describe, expect, it } from 'vitest';
import type { Factory, Unit, UnitRecord, UnitRun } from '#lib/api/types';
import { exportName, exportReport } from './export';

const unit = {
	id: 'abcdef12-3456',
	title: 'Fix the\nlogin: état!',
	request: 'It fails.',
	branch: '',
	factory_id: 'f1',
	line_id: 'a',
	state: 'stalled',
	reason: 'install failed'
} as Unit;

const factories = [
	{ id: 'f1', name: 'Shop', lines: [{ automation_id: 'a', name: 'Coder' }] }
] as Factory[];

function record(patch: Partial<UnitRecord>): UnitRecord {
	return {
		id: 'x',
		unit_id: unit.id,
		at: '2026-12-23T10:00:00Z',
		kind: 'received',
		actor: 'Ana',
		factory_id: 'f1',
		line_id: 'a',
		node_id: '',
		from_line_id: '',
		from_state: '',
		to_state: '',
		text: '',
		usage: null,
		...patch
	};
}

const run: UnitRun = {
	id: 'run-1',
	unit_id: unit.id,
	factory_id: 'f1',
	line_id: 'a',
	line_name: 'Coder',
	exit_id: '',
	model: 'claude-opus-5-5',
	status: 'failed',
	paused: false,
	activity: '',
	turns: 2,
	tool_calls: 1,
	input_tokens: 10,
	cache_read_tokens: 20,
	cache_write_tokens: 30,
	output_tokens: 40,
	context_tokens: 60,
	context_window: 0,
	cost_usd: null,
	quota: null,
	error: 'boom',
	started_at: '2026-12-23T10:00:05Z',
	ended_at: '2026-12-23T10:01:10Z'
};

const source = {
	unit,
	factories,
	runs: [run],
	records: [
		record({
			text: 'It fails.',
			usage: { input_tokens: 11, cache_read_tokens: 13, cache_write_tokens: 14, output_tokens: 12 }
		}),
		record({ at: '2026-12-23T10:00:09Z', kind: 'action', actor: 'Coder', text: 'Bash: ls' }),
		record({
			at: '2026-12-23T10:00:10Z',
			kind: 'result',
			actor: 'Coder',
			text: `\`\`\`\n${'line\n'.repeat(500)}end`
		})
	],
	attachments: [{ id: 'i', unit_id: unit.id, name: 'shot.png', media_type: 'image/png', size: 2048, at: '' }],
	diagnoses: [],
	exportedAt: '2026-12-23T11:00:00Z'
};

describe('exportReport', () => {
	const report = exportReport(source);

	it('writes what a response spent under its first record', () => {
		expect(report).toContain('- Tokens: 11 input, 12 output, 13 cache read, 14 cache write');
	});

	it.each([
		'# Fix the login: état!',
		'- Unit: abcdef12-3456',
		'- Factory: Shop',
		'- Line: Coder',
		'- State: Stalled',
		'- Exported: 2026-12-23T11:00:00Z',
		'- Run: run-1',
		'- Model: claude-opus-5-5',
		'- Duration: 1 min 5 s',
		'- Turns: 2',
		'- Tool calls: 1',
		'- Tokens: 10 input, 40 output, 20 cache read, 30 cache write',
		'- Cost: Unknown',
		'boom',
		'install failed',
		'- shot.png (2 kB)'
	])('holds %s', (part) => {
		expect(report.toLowerCase()).toContain(part.toLowerCase());
	});

	it('puts each run where it started in the timeline', () => {
		const order = ['· Received ·', 'Run 1 · Coder · Failed', '· Action ·', '· Result ·'].map((part) =>
			report.indexOf(part)
		);
		expect(order.every((at) => at >= 0)).toBe(true);
		expect(order).toEqual([...order].sort((a, b) => a - b));
	});

	it('keeps a long text whole in a block its own backticks cannot close', () => {
		expect(report).toContain(`\`\`\`\`\n\`\`\`\n${'line\n'.repeat(500)}end\n\`\`\`\``);
	});

	it('holds the advice Doctor gave', () => {
		const diagnosed = exportReport({
			...source,
			diagnoses: [{ status: 'succeeded', summary: 'Too slow', advice: [], created_at: 'now', provider: 'claude', model: '' } as never]
		});
		expect(diagnosed).toContain('## Doctor');
		expect(diagnosed).toContain('Too slow');
	});

	it('says when there is nothing', () => {
		const empty = exportReport({ ...source, runs: [], records: [], attachments: [] });
		expect(empty).toContain('Nothing was recorded');
		expect(empty).not.toContain('## Images');
	});
});

describe('exportName', () => {
	it.each([
		['Fix the\nlogin: état!', 'fix-the-login-etat-abcdef12.md'],
		['***', 'unit-abcdef12.md'],
		['a'.repeat(90), `${'a'.repeat(60)}-abcdef12.md`]
	])('names %j', (title, name) => {
		expect(exportName({ ...unit, title })).toBe(name);
	});
});
