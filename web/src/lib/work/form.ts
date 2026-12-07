import type { EntryForm, FormField, FormFieldKind, FormUpload } from '#lib/api/types';

export const MAX_FIELDS = 30;
export const MAX_LABEL = 80;
export const MAX_OPTIONS = 20;
export const MAX_OPTION = 60;
export const MAX_IMAGE_BYTES = 5 * 1024 * 1024;
export const IMAGE_TYPES = ['image/png', 'image/jpeg', 'image/gif', 'image/webp'];

export const FIELD_KINDS: { kind: FormFieldKind; label: string }[] = [
	{ kind: 'text', label: 'Text' },
	{ kind: 'long_text', label: 'Long text' },
	{ kind: 'number', label: 'Number' },
	{ kind: 'choice', label: 'Choice' },
	{ kind: 'image', label: 'Image' }
];

export function fieldKindLabel(kind: FormFieldKind): string {
	return FIELD_KINDS.find((k) => k.kind === kind)?.label ?? kind;
}

export function keyOf(label: string, taken: string[]): string {
	const base =
		label
			.normalize('NFKD')
			.replace(/[̀-ͯ]/g, '')
			.toLowerCase()
			.replace(/[^a-z0-9]+/g, '_')
			.replace(/^_+|_+$/g, '')
			.replace(/^[0-9_]+/, '')
			.slice(0, 36) || 'field';
	if (!taken.includes(base)) return base;
	let n = 2;
	while (taken.includes(`${base}_${n}`)) n += 1;
	return `${base}_${n}`;
}

export function withFieldAdded(form: EntryForm | null, kind: FormFieldKind): EntryForm {
	const fields = form?.fields ?? [];
	if (fields.length >= MAX_FIELDS) return { fields };
	const label = fieldKindLabel(kind);
	const taken = fields.map((f) => f.key);
	const field: FormField = {
		key: keyOf(label, taken),
		label,
		kind,
		required: false,
		options: kind === 'choice' ? ['Option 1', 'Option 2'] : []
	};
	return { fields: [...fields, field] };
}

export function withFieldEdited(form: EntryForm, index: number, patch: Partial<FormField>): EntryForm {
	return {
		fields: form.fields.map((f, i) => {
			if (i !== index) return f;
			const next = { ...f, ...patch };
			if (patch.kind && patch.kind !== f.kind) {
				next.options = patch.kind === 'choice' ? ['Option 1', 'Option 2'] : [];
			}
			return next;
		})
	};
}

export function withFieldLabelled(form: EntryForm, index: number, label: string): EntryForm {
	const field = form.fields[index];
	if (!field) return form;
	const taken = form.fields.filter((_, i) => i !== index).map((f) => f.key);
	const untouched = field.key === keyOf(field.label, taken);
	return withFieldEdited(form, index, untouched ? { label, key: keyOf(label, taken) } : { label });
}

export function withFieldRemoved(form: EntryForm, index: number): EntryForm {
	return { fields: form.fields.filter((_, i) => i !== index) };
}

export function withFieldMoved(form: EntryForm, index: number, by: -1 | 1): EntryForm {
	const to = index + by;
	if (to < 0 || to >= form.fields.length) return form;
	const fields = [...form.fields];
	[fields[index], fields[to]] = [fields[to], fields[index]];
	return { fields };
}

export function withOptionsText(form: EntryForm, index: number, text: string): EntryForm {
	return withFieldEdited(form, index, { options: text.split('\n') });
}

export function optionsText(field: FormField): string {
	return field.options.join('\n');
}

export function fieldProblem(field: FormField): string | null {
	const label = field.label.trim();
	if (label === '') return 'Label required';
	if (label.length > MAX_LABEL) return `At most ${MAX_LABEL} characters`;
	if (field.kind !== 'choice') return null;
	const options = field.options.map((o) => o.trim());
	if (options.length === 0 || options.some((o) => o === '')) return 'Give each choice a name';
	if (options.length > MAX_OPTIONS) return `At most ${MAX_OPTIONS} choices`;
	if (options.some((o) => o.length > MAX_OPTION)) return `Each choice has at most ${MAX_OPTION} characters`;
	if (new Set(options).size !== options.length) return 'Choices must differ';
	return null;
}

export function formProblem(form: EntryForm | null): string | null {
	if (!form) return null;
	return form.fields.map(fieldProblem).find((p) => p !== null) ?? null;
}

export function cleanedForm(form: EntryForm): EntryForm {
	return {
		fields: form.fields.map((f) => ({
			...f,
			label: f.label.trim(),
			options: f.kind === 'choice' ? f.options.map((o) => o.trim()) : []
		}))
	};
}

export type FieldValue = string | FormUpload | null;
export type Values = Record<string, FieldValue>;

export function emptyValues(form: EntryForm): Values {
	return Object.fromEntries(form.fields.map((f) => [f.key, null]));
}

function filled(value: FieldValue | undefined): boolean {
	if (value === null || value === undefined) return false;
	return typeof value === 'string' ? value.trim() !== '' : true;
}

export function missingField(form: EntryForm, values: Values): FormField | null {
	return form.fields.find((f) => f.required && !filled(values[f.key])) ?? null;
}

export function submittable(form: EntryForm, values: Values): boolean {
	return form.fields.length > 0 && missingField(form, values) === null;
}

export function fieldsOf(form: EntryForm, values: Values): Record<string, string | FormUpload> {
	const out: Record<string, string | FormUpload> = {};
	for (const f of form.fields) {
		const value = values[f.key];
		if (filled(value)) out[f.key] = value as string | FormUpload;
	}
	return out;
}

export function imageProblem(file: { type: string; size: number }): string | null {
	if (!IMAGE_TYPES.includes(file.type)) return 'Use a png, jpeg, gif or webp image';
	if (file.size > MAX_IMAGE_BYTES) return 'At most 5 MB';
	return null;
}

export function sizeLabel(bytes: number): string {
	if (bytes < 1024) return `${bytes} B`;
	if (bytes < 1024 * 1024) return `${Math.ceil(bytes / 1024)} KB`;
	return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function uploadOf(name: string, type: string, dataUrl: string): FormUpload {
	return { name, type, data: dataUrl.slice(dataUrl.indexOf(',') + 1) };
}

export function readUpload(file: File): Promise<FormUpload> {
	return new Promise((resolve, reject) => {
		const reader = new FileReader();
		reader.onload = () => resolve(uploadOf(file.name, file.type, String(reader.result)));
		reader.onerror = () => reject(new Error(`${file.name} could not be read`));
		reader.readAsDataURL(file);
	});
}
