import type { UnitRecord } from '#lib/api/types';

export type FileStatus = 'added' | 'modified' | 'deleted' | 'renamed';
export type LineKind = 'hunk' | 'context' | 'added' | 'removed' | 'note';
export type View = 'journal' | 'changes' | 'usage';

export interface DiffLine {
	kind: LineKind;
	text: string;
	old: number | null;
	new: number | null;
}

export interface ChangedFile {
	path: string;
	from: string;
	status: FileStatus;
	added: number;
	removed: number;
	binary: boolean;
	lines: DiffLine[];
}

export interface FolderGroup {
	folder: string;
	files: ChangedFile[];
}

const LEGACY = 'Changes in the working copy:';
const TOO_LARGE = /^\(\d+ bytes: longer than the journal keeps\)$/;
const STATUS_LABELS: Record<FileStatus, string> = {
	added: 'Added',
	modified: 'Modified',
	deleted: 'Deleted',
	renamed: 'Renamed'
};
const STATUS_LETTERS: Record<FileStatus, string> = {
	added: 'A',
	modified: 'M',
	deleted: 'D',
	renamed: 'R'
};
const HUNK = /^@@ -(\d+)(?:,\d+)? \+(\d+)/;
const ESCAPES: Record<string, string> = { t: '\t', n: '\n' };

export function statusLabel(status: FileStatus): string {
	return STATUS_LABELS[status];
}

export function statusLetter(status: FileStatus): string {
	return STATUS_LETTERS[status];
}

export function latestChanges(records: UnitRecord[]): UnitRecord | null {
	return (
		records.findLast(
			(r) => r.kind === 'changes' || (r.kind === 'output' && r.text.startsWith(LEGACY))
		) ?? null
	);
}

function unquoted(path: string): string {
	if (!path.startsWith('"')) return path.replace(/\t$/, '');
	return path.slice(1, -1).replace(/\\(.)/g, (_, c: string) => ESCAPES[c] ?? c);
}

function headerPath(header: string): string {
	const rest = header.slice('diff --git '.length);
	return unquoted(rest.slice((rest.length + 1) / 2)).slice(2);
}

const LINE_KINDS: Record<string, LineKind> = {
	'+': 'added',
	'-': 'removed',
	' ': 'context',
	'\\': 'note'
};

function fileOf(block: string[]): ChangedFile {
	const file: ChangedFile = {
		path: headerPath(block[0]),
		from: '',
		status: 'modified',
		added: 0,
		removed: 0,
		binary: false,
		lines: []
	};
	let inHunk = false;
	let before = 0;
	let after = 0;
	for (const line of block.slice(1)) {
		if (line.startsWith('@@')) {
			inHunk = true;
			const [, from = '0', to = '0'] = HUNK.exec(line) ?? [];
			before = Number(from);
			after = Number(to);
			file.lines.push({ kind: 'hunk', text: line, old: null, new: null });
		} else if (inHunk) {
			const kind = LINE_KINDS[line[0]];
			if (!kind) continue;
			if (kind === 'added') file.added += 1;
			if (kind === 'removed') file.removed += 1;
			const inFormer = kind === 'removed' || kind === 'context';
			const inNew = kind === 'added' || kind === 'context';
			file.lines.push({
				kind,
				text: kind === 'note' ? line.slice(2) : line.slice(1),
				old: inFormer ? before++ : null,
				new: inNew ? after++ : null
			});
		} else if (line.startsWith('new file mode')) {
			file.status = 'added';
		} else if (line.startsWith('deleted file mode')) {
			file.status = 'deleted';
		} else if (line.startsWith('rename from ')) {
			file.status = 'renamed';
			file.from = unquoted(line.slice('rename from '.length));
		} else if (line.startsWith('rename to ')) {
			file.path = unquoted(line.slice('rename to '.length));
		} else if (line.startsWith('Binary files ')) {
			file.binary = true;
		}
	}
	return file;
}

export function changesOf(text: string): { files: ChangedFile[]; tooLarge: boolean } {
	const body = text.startsWith(LEGACY) ? text.slice(LEGACY.length).trim() : text;
	const blocks: string[][] = [];
	for (const line of body.split('\n')) {
		if (line.startsWith('diff --git ')) blocks.push([line]);
		else blocks.at(-1)?.push(line);
	}
	return { files: blocks.map(fileOf), tooLarge: TOO_LARGE.test(body) };
}

export function folderOf(path: string): string {
	return path.slice(0, path.lastIndexOf('/') + 1);
}

export function nameOf(path: string): string {
	return path.slice(path.lastIndexOf('/') + 1);
}

export function sortedFiles(files: ChangedFile[]): ChangedFile[] {
	return [...files].sort(
		(a, b) =>
			folderOf(a.path).localeCompare(folderOf(b.path)) ||
			nameOf(a.path).localeCompare(nameOf(b.path))
	);
}

export function folderGroups(files: ChangedFile[]): FolderGroup[] {
	const groups: FolderGroup[] = [];
	for (const file of files) {
		const folder = folderOf(file.path);
		const last = groups.at(-1);
		if (last?.folder === folder) last.files.push(file);
		else groups.push({ folder, files: [file] });
	}
	return groups;
}

export function totalsOf(files: ChangedFile[]) {
	return {
		label: `${files.length} ${files.length === 1 ? 'file' : 'files'} changed`,
		added: files.reduce((sum, file) => sum + file.added, 0),
		removed: files.reduce((sum, file) => sum + file.removed, 0)
	};
}

export function stepped(at: number, by: number, count: number): number {
	return (at + by + count) % count;
}

export function chosenView(picked: View | null, going: boolean, files: number, read: boolean): View {
	if (!read) return 'journal';
	return picked ?? (!going && files > 0 ? 'changes' : 'journal');
}
