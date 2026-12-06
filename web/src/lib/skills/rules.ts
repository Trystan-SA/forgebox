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
