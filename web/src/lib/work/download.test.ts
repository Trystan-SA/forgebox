import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Unit } from '#lib/api/types';
import { listAttachments, listDiagnoses, listJournal, listRuns } from '#lib/api/client';
import { downloadExport } from './download';

vi.mock('#lib/api/client', () => ({
	listRuns: vi.fn(),
	listJournal: vi.fn(),
	listAttachments: vi.fn(),
	listDiagnoses: vi.fn()
}));

const unit = { id: 'abcdef12', title: 'T', request: '', branch: '', reason: '', state: '' } as Unit;
const click = vi.fn();
const create = vi.fn(() => 'blob:x');

beforeEach(() => {
	vi.stubGlobal('URL', { createObjectURL: create, revokeObjectURL: vi.fn() });
	vi.stubGlobal('document', { createElement: () => ({ click }) });
	for (const read of [listRuns, listJournal, listAttachments, listDiagnoses]) vi.mocked(read).mockResolvedValue([]);
});

afterEach(() => {
	vi.unstubAllGlobals();
	vi.clearAllMocks();
});

describe('downloadExport', () => {
	it('writes one file', async () => {
		await downloadExport(unit, []);
		expect(click).toHaveBeenCalledTimes(1);
	});

	it.each([
		['runs', listRuns],
		['journal', listJournal],
		['images', listAttachments],
		['diagnoses', listDiagnoses]
	])('writes no file when the %s cannot be read', async (_, read) => {
		vi.mocked(read).mockRejectedValue(new Error('down'));
		await expect(downloadExport(unit, [])).rejects.toThrow('down');
		expect(create).not.toHaveBeenCalled();
		expect(click).not.toHaveBeenCalled();
	});
});
