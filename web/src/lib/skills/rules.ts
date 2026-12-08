export const NAME_MAX = 64;
export const DESCRIPTION_MAX = 1024;
export const INSTRUCTIONS_MAX = 20000;

const NAME_PATTERN = /^[a-z0-9]+(-[a-z0-9]+)*$/;

export type Field = 'name' | 'description' | 'instructions';

export type FieldErrors = Partial<Record<Field, string>>;

export interface Draft {
	name: string;
	description: string;
	instructions: string;
}

export function validateName(name: string): string | null {
	if (name === '') return 'Enter a name.';
	if (name.length > NAME_MAX) return `At most ${NAME_MAX} characters.`;
	if (!NAME_PATTERN.test(name)) {
		return 'Lowercase letters, digits and single dashes, not at the start or the end.';
	}
	return null;
}

export function validateDescription(description: string): string | null {
	const text = description.trim();
	if (text === '') return 'Say when an agent should use it.';
	if (text.length > DESCRIPTION_MAX) return `At most ${DESCRIPTION_MAX} characters.`;
	return null;
}

export function validateInstructions(instructions: string): string | null {
	const text = instructions.trim();
	if (text === '') return 'Write the instructions.';
	if (text.length > INSTRUCTIONS_MAX) return `At most ${INSTRUCTIONS_MAX} characters.`;
	return null;
}

export function validateDraft(draft: Draft): FieldErrors {
	const errors: FieldErrors = {};
	const name = validateName(draft.name);
	const description = validateDescription(draft.description);
	const instructions = validateInstructions(draft.instructions);
	if (name) errors.name = name;
	if (description) errors.description = description;
	if (instructions) errors.instructions = instructions;
	return errors;
}

export function trimmed(draft: Draft): Draft {
	return {
		name: draft.name,
		description: draft.description.trim(),
		instructions: draft.instructions.trim()
	};
}

export function fieldOfRefusal(status: number, message: string | null): Field | null {
	if (status === 409) return 'name';
	if (status !== 400 || message === null) return null;
	const text = message.toLowerCase();
	if (text.includes('name')) return 'name';
	if (text.includes('description')) return 'description';
	if (text.includes('instructions')) return 'instructions';
	return null;
}

export function nameFromQuery(query: string): string {
	return query
		.toLowerCase()
		.replace(/[^a-z0-9]+/g, '-')
		.replace(/^-+|-+$/g, '')
		.slice(0, NAME_MAX)
		.replace(/-+$/, '');
}

const FRONT_MATTER = /^---\r?\n([\s\S]*?)\r?\n---[ \t]*(?:\r?\n|$)/;
const DERIVED_MAX = 200;

function unquoted(value: string): string {
	const text = value.trim();
	const quote = text[0];
	return (quote === '"' || quote === "'") && text.endsWith(quote) && text.length > 1
		? text.slice(1, -1).trim()
		: text;
}

function firstLine(text: string): string {
	const line = text.split(/\r?\n/).find((l) => l.trim() !== '') ?? '';
	const plain = line.replace(/^\s*#+\s*/, '').trim();
	if (plain.length <= DERIVED_MAX) return plain;
	return plain.slice(0, DERIVED_MAX).replace(/\s+\S*$/, '').trim() || plain.slice(0, DERIVED_MAX);
}

export function splitSkill(text: string): { description: string; instructions: string } {
	if (text.trim() === '') return { description: '', instructions: '' };
	const front = FRONT_MATTER.exec(text);
	if (!front) return { description: firstLine(text), instructions: text };
	const body = text.slice(front[0].length).replace(/^\s*\n/, '');
	const declared = /^description:(.*)$/m.exec(front[1]);
	const description = declared ? unquoted(declared[1]) : '';
	return { description: description || firstLine(body), instructions: body };
}
