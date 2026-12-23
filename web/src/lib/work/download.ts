import type { Factory, Unit } from '#lib/api/types';
import { listAttachments, listDiagnoses, listJournal, listRuns } from '#lib/api/client';
import { exportName, exportReport } from '#lib/work/export';

export async function downloadExport(unit: Unit, factories: Factory[]): Promise<void> {
	const [runs, records, attachments, diagnoses] = await Promise.all([
		listRuns(unit.id),
		listJournal(unit.id),
		listAttachments(unit.id),
		listDiagnoses(unit.id)
	]);
	const report = exportReport({
		unit,
		factories,
		runs,
		records,
		attachments,
		diagnoses,
		exportedAt: new Date().toISOString()
	});
	const url = URL.createObjectURL(new Blob([report], { type: 'text/markdown' }));
	const link = document.createElement('a');
	link.href = url;
	link.download = exportName(unit);
	link.click();
	URL.revokeObjectURL(url);
}
