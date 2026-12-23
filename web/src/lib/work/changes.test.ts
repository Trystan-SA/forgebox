import { describe, expect, it } from 'vitest';
import type { UnitRecord } from '#lib/api/types';
import {
	changesOf,
	chosenView,
	folderGroups,
	latestChanges,
	sortedFiles,
	statusLabel,
	statusLetter,
	stepped,
	totalsOf
} from '#lib/work/changes';

function record(kind: UnitRecord['kind'], text: string, id = text): UnitRecord {
	return { id, kind, text } as UnitRecord;
}

const modified = `diff --git a/src/lib.rs b/src/lib.rs
index 111..222 100644
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1,2 +1,2 @@
 fn a() {}
---- old
+++ new`;

const added = `diff --git a/docs/my notes.md b/docs/my notes.md
new file mode 100644
index 000..222
--- /dev/null
+++ b/docs/my notes.md\t
@@ -0,0 +1 @@
+hello
\\ No newline at end of file`;

const empty = `diff --git a/empty b/empty
new file mode 100644
index 000..e69`;

const deleted = `diff --git a/old.txt b/old.txt
deleted file mode 100644
index 222..000
--- a/old.txt
+++ /dev/null
@@ -1 +0,0 @@
-bye`;

const renamed = `diff --git a/a.ts b/b/c.ts
similarity index 100%
rename from a.ts
rename to b/c.ts`;

const binary = `diff --git a/logo.png b/logo.png
new file mode 100644
index 000..222
Binary files /dev/null and b/logo.png differ`;

const quoted = `diff --git "a/say \\"hi\\"" "b/say \\"hi\\""
new file mode 100644
index 000..e69`;

describe('changesOf', () => {
	it.each([
		['a modified file', modified, 'src/lib.rs', 'modified', '', 1, 1, false],
		['an added file', added, 'docs/my notes.md', 'added', '', 1, 0, false],
		['an added empty file', empty, 'empty', 'added', '', 0, 0, false],
		['a deleted file', deleted, 'old.txt', 'deleted', '', 0, 1, false],
		['a renamed file', renamed, 'b/c.ts', 'renamed', 'a.ts', 0, 0, false],
		['a binary file', binary, 'logo.png', 'added', '', 0, 0, true],
		['a quoted path', quoted, 'say "hi"', 'added', '', 0, 0, false]
	])('reads %s', (_, text, path, status, from, addedLines, removed, isBinary) => {
		const { files } = changesOf(text);
		expect(files).toHaveLength(1);
		expect(files[0]).toMatchObject({ path, status, from, added: addedLines, removed, binary: isBinary });
	});

	it('reads every file, past what git printed before the first', () => {
		const text = `warning: something\n${modified}\n${deleted}\n`;
		expect(changesOf(text).files.map((file) => file.path)).toEqual(['src/lib.rs', 'old.txt']);
	});

	it('marks each line of a diff', () => {
		expect(changesOf(modified).files[0].lines.map((line) => line.kind)).toEqual([
			'hunk',
			'context',
			'removed',
			'added'
		]);
	});

	it.each([
		['an empty diff', '(no output)', false],
		['a diff too large to keep', '(1200000 bytes: longer than the journal keeps)', true]
	])('has no file for %s', (_, text, tooLarge) => {
		expect(changesOf(text)).toEqual({ files: [], tooLarge });
	});
});

describe('latestChanges', () => {
	it.each([
		['no record', [], null],
		['other records', [record('output', 'done')], null],
		['the last one', [record('changes', 'one'), record('changes', 'two')], 'two'],
		['one written as an output', [record('output', 'Changes in the working copy:\nx', 'old')], 'old']
	])('finds %s', (_, records, id) => {
		expect(latestChanges(records)?.id ?? null).toBe(id);
	});
});

const bare = (path: string) => changesOf(`diff --git a/${path} b/${path}`).files[0];

describe('the lines of a diff', () => {
	it('are numbered in the former and the new file, without their sign', () => {
		const text = `diff --git a/x b/x
@@ -12,3 +12,4 @@ fn x()
 kept
-gone
+new
+more
 last
\\ No newline at end of file`;
		expect(changesOf(text).files[0].lines.map((l) => [l.kind, l.old, l.new, l.text])).toEqual([
			['hunk', null, null, '@@ -12,3 +12,4 @@ fn x()'],
			['context', 12, 12, 'kept'],
			['removed', 13, null, 'gone'],
			['added', null, 13, 'new'],
			['added', null, 14, 'more'],
			['context', 14, 15, 'last'],
			['note', null, null, 'No newline at end of file']
		]);
	});
});

describe('sortedFiles', () => {
	it('orders by folder, then by name', () => {
		const files = ['z.md', 'web/src/b.ts', 'web/a.ts', 'web/src/a.ts', 'a.md'].map(bare);
		expect(sortedFiles(files).map((f) => f.path)).toEqual([
			'a.md',
			'z.md',
			'web/a.ts',
			'web/src/a.ts',
			'web/src/b.ts'
		]);
	});
});

describe('folderGroups', () => {
	it('puts the files under their folder', () => {
		const groups = folderGroups(sortedFiles(['a.md', 'web/b.ts', 'web/a.ts'].map(bare)));
		expect(groups.map((g) => [g.folder, g.files.map((f) => f.path)])).toEqual([
			['', ['a.md']],
			['web/', ['web/a.ts', 'web/b.ts']]
		]);
	});
});

describe('totalsOf', () => {
	it('counts the files and their lines', () => {
		const files = [changesOf(modified).files[0], changesOf(added).files[0]];
		expect(totalsOf(files)).toEqual({ label: '2 files changed', added: 2, removed: 1 });
		expect(totalsOf(files.slice(1)).label).toBe('1 file changed');
	});
});

describe('stepped', () => {
	it.each([
		['the next', 0, 1, 1],
		['round to the first', 2, 1, 0],
		['round to the last', 0, -1, 2]
	])('goes to %s', (_, at, by, to) => {
		expect(stepped(at, by, 3)).toBe(to);
	});
});

describe('chosenView', () => {
	it.each([
		['the journal while the run goes', null, true, 3, true, 'journal'],
		['the changes once it ended', null, false, 3, true, 'changes'],
		['the journal when nothing changed', null, false, 0, true, 'journal'],
		['what the person picked', 'journal' as const, false, 3, true, 'journal'],
		['the journal, which says why, until it is read', 'changes' as const, false, 0, false, 'journal']
	])('shows %s', (_, picked, going, files, read, view) => {
		expect(chosenView(picked, going, files, read)).toBe(view);
	});
});

describe('statusLabel', () => {
	it.each([
		['added', 'Added'],
		['modified', 'Modified'],
		['deleted', 'Deleted'],
		['renamed', 'Renamed']
	] as const)('says %s', (status, label) => {
		expect(statusLabel(status)).toBe(label);
	});
});

describe('statusLetter', () => {
	it.each([
		['added', 'A'],
		['modified', 'M'],
		['deleted', 'D'],
		['renamed', 'R']
	] as const)('marks %s', (status, letter) => {
		expect(statusLetter(status)).toBe(letter);
	});
});
