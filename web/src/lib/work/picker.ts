export function moveIndex(current: number, key: string, count: number): number {
	if (count <= 0) return 0;
	switch (key) {
		case 'ArrowDown':
			return Math.min(count - 1, current + 1);
		case 'ArrowUp':
			return Math.max(0, current - 1);
		case 'Home':
			return 0;
		case 'End':
			return count - 1;
		default:
			return current;
	}
}
