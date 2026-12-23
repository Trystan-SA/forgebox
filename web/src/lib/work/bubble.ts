const GAP = 6;
const EDGE = 8;

export function placeBubble(
	anchor: { left: number; top: number; bottom: number },
	bubble: { width: number; height: number },
	view: { width: number; height: number }
): { left: number; top: number } {
	const under = anchor.bottom + GAP;
	const fits = under + bubble.height <= view.height - EDGE;
	return {
		left: Math.max(EDGE, Math.min(anchor.left, view.width - bubble.width - EDGE)),
		top: fits ? under : Math.max(EDGE, anchor.top - GAP - bubble.height)
	};
}
