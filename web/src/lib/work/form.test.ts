import { describe, expect, it } from 'vitest';
import type { EntryForm, FormField } from '#lib/api/types';
import {
	cleanedForm,
	emptyValues,
	fieldProblem,
	fieldsOf,
	formProblem,
	imageProblem,
	keyOf,
	MAX_FIELDS,
	missingField,
	optionsText,
	sizeLabel,
	submittable,
	uploadOf,
	withFieldAdded,
	withFieldEdited,
	withFieldLabelled,
	withFieldMoved,
	withFieldRemoved,
	withOptionsText
} from './form';

const field = (key: string, over: Partial<FormField> = {}): FormField => ({
	key,
	label: key,
	kind: 'text',
	required: false,
	options: [],
	...over
});

const form = (...fields: FormField[]): EntryForm => ({ fields });

describe('keyOf', () => {
	it.each([
		['Title', [], 'title'],
		['Cart returns 500', [], 'cart_returns_500'],
		['Élément', [], 'element'],
		['  --  ', [], 'field'],
		['123 go', [], 'go'],
		['Title', ['title'], 'title_2'],
		['Title', ['title', 'title_2'], 'title_3']
	])('%s taken %j gives %s', (label, taken, expected) => {
		expect(keyOf(label, taken)).toBe(expected);
	});

	it('stays within 40 characters', () => {
		expect(keyOf('a'.repeat(100), []).length).toBeLessThanOrEqual(40);
	});
});

describe('adding and editing fields', () => {
	it('adds a field named after its kind with a fresh key', () => {
		const one = withFieldAdded(null, 'text');
		const two = withFieldAdded(one, 'text');
		expect(two.fields.map((f) => [f.key, f.label, f.kind])).toEqual([
			['text', 'Text', 'text'],
			['text_2', 'Text', 'text']
		]);
	});

	it('gives a choice two starting options', () => {
		expect(withFieldAdded(null, 'choice').fields[0].options).toEqual(['Option 1', 'Option 2']);
	});

	it('stops at the maximum', () => {
		let f: EntryForm | null = null;
		for (let i = 0; i < MAX_FIELDS + 3; i += 1) f = withFieldAdded(f, 'text');
		expect(f?.fields).toHaveLength(MAX_FIELDS);
	});

	it('renaming follows the key while it was generated, and stops once it was set', () => {
		const added = withFieldAdded(null, 'text');
		const renamed = withFieldLabelled(added, 0, 'Cart error');
		expect(renamed.fields[0]).toMatchObject({ label: 'Cart error', key: 'cart_error' });
		const kept = withFieldLabelled(withFieldEdited(added, 0, { key: 'custom' }), 0, 'Other');
		expect(kept.fields[0]).toMatchObject({ label: 'Other', key: 'custom' });
	});

	it('changing the kind resets the options', () => {
		const choice = withFieldAdded(null, 'choice');
		expect(withFieldEdited(choice, 0, { kind: 'text' }).fields[0].options).toEqual([]);
		expect(withFieldEdited(withFieldAdded(null, 'text'), 0, { kind: 'choice' }).fields[0].options).toHaveLength(2);
	});

	it('removes and moves fields', () => {
		const f = form(field('a'), field('b'), field('c'));
		expect(withFieldRemoved(f, 1).fields.map((x) => x.key)).toEqual(['a', 'c']);
		expect(withFieldMoved(f, 2, -1).fields.map((x) => x.key)).toEqual(['a', 'c', 'b']);
		expect(withFieldMoved(f, 0, -1)).toBe(f);
		expect(withFieldMoved(f, 2, 1)).toBe(f);
	});

	it('edits options one per line', () => {
		const f = withOptionsText(withFieldAdded(null, 'choice'), 0, 'bug\nidea');
		expect(optionsText(f.fields[0])).toBe('bug\nidea');
	});
});

describe('problems', () => {
	it.each<[Partial<FormField>, string | null]>([
		[{}, null],
		[{ label: ' ' }, 'Label required'],
		[{ label: 'x'.repeat(81) }, 'At most 80 characters'],
		[{ kind: 'choice', options: [] }, 'Give each choice a name'],
		[{ kind: 'choice', options: ['a', ' '] }, 'Give each choice a name'],
		[{ kind: 'choice', options: ['a', 'a'] }, 'Choices must differ'],
		[{ kind: 'choice', options: ['a', 'b'] }, null],
		[{ kind: 'choice', options: Array.from({ length: 21 }, (_, i) => `o${i}`) }, 'At most 20 choices'],
		[{ kind: 'choice', options: ['x'.repeat(61)] }, 'Each choice has at most 60 characters']
	])('%j gives %s', (over, expected) => {
		expect(fieldProblem(field('a', over))).toBe(expected);
	});

	it('a form reports its first problem, and no form has none', () => {
		expect(formProblem(null)).toBeNull();
		expect(formProblem(form(field('a'), field('b', { label: '' })))).toBe('Label required');
		expect(formProblem(form())).toBeNull();
	});

	it('cleaning trims labels and choices and drops options of other kinds', () => {
		const cleaned = cleanedForm(
			form(field('a', { label: ' A ' }), field('b', { kind: 'choice', options: [' x ', 'y'] }), field('c', { options: ['z'] }))
		);
		expect(cleaned.fields.map((f) => [f.label, f.options])).toEqual([['A', []], ['b', ['x', 'y']], ['c', []]]);
	});
});

describe('filling a form', () => {
	const f = form(field('title', { required: true }), field('note'), field('shot', { kind: 'image' }));

	it('starts empty and cannot be sent while a required field is missing', () => {
		expect(emptyValues(f)).toEqual({ title: null, note: null, shot: null });
		expect(missingField(f, emptyValues(f))?.key).toBe('title');
		expect(submittable(f, emptyValues(f))).toBe(false);
		expect(submittable(f, { ...emptyValues(f), title: '  ' })).toBe(false);
	});

	it('can be sent once the required fields are filled', () => {
		expect(submittable(f, { ...emptyValues(f), title: 'x' })).toBe(true);
	});

	it('a form with no field cannot be sent', () => {
		expect(submittable(form(), {})).toBe(false);
	});

	it('sends only the filled fields', () => {
		const upload = { name: 'a.png', type: 'image/png', data: 'AA==' };
		expect(fieldsOf(f, { title: 'x', note: ' ', shot: upload })).toEqual({ title: 'x', shot: upload });
	});
});

describe('images', () => {
	it.each([
		[{ type: 'image/png', size: 10 }, null],
		[{ type: 'image/svg+xml', size: 10 }, 'Use a png, jpeg, gif or webp image'],
		[{ type: 'image/png', size: 5 * 1024 * 1024 + 1 }, 'At most 5 MB']
	])('%j gives %s', (file, expected) => {
		expect(imageProblem(file)).toBe(expected);
	});

	it.each([
		[12, '12 B'],
		[1500, '2 KB'],
		[3 * 1024 * 1024, '3.0 MB']
	])('%d bytes read %s', (bytes, expected) => {
		expect(sizeLabel(bytes)).toBe(expected);
	});

	it('keeps the base64 part of a data URL', () => {
		expect(uploadOf('a.png', 'image/png', 'data:image/png;base64,AAEC')).toEqual({
			name: 'a.png',
			type: 'image/png',
			data: 'AAEC'
		});
	});
});
