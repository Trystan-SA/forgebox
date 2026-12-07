import type { Pan, Size } from '#lib/work/canvas';
import type { Rect } from '#lib/work/layout';

export interface Frame {
	x: number;
	y: number;
	w: number;
	h: number;
}

const MARGIN = 48;

export function worldOf(nodes: Rect[], viewport: Frame): Frame {
	let left = viewport.x;
	let top = viewport.y;
	let right = viewport.x + viewport.w;
	let bottom = viewport.y + viewport.h;
	for (const node of nodes) {
		left = Math.min(left, node.x);
		top = Math.min(top, node.y);
		right = Math.max(right, node.x + node.w);
		bottom = Math.max(bottom, node.y + node.h);
	}
	return { x: left - MARGIN, y: top - MARGIN, w: right - left + MARGIN * 2, h: bottom - top + MARGIN * 2 };
}

export interface Fit {
	scale: number;
	dx: number;
	dy: number;
}

export function fitOf(world: Frame, box: Size): Fit {
	const scale = Math.min(box.width / world.w, box.height / world.h);
	return {
		scale,
		dx: (box.width - world.w * scale) / 2 - world.x * scale,
		dy: (box.height - world.h * scale) / 2 - world.y * scale
	};
}

export function toMini(frame: Frame, fit: Fit): Frame {
	return {
		x: frame.x * fit.scale + fit.dx,
		y: frame.y * fit.scale + fit.dy,
		w: frame.w * fit.scale,
		h: frame.h * fit.scale
	};
}

export function panAt(point: Pan, fit: Fit, viewport: Size, nodes: Rect[] = []): Pan {
	let x = (point.x - fit.dx) / fit.scale;
	let y = (point.y - fit.dy) / fit.scale;
	if (nodes.length > 0) {
		const left = Math.min(...nodes.map((n) => n.x));
		const top = Math.min(...nodes.map((n) => n.y));
		const right = Math.max(...nodes.map((n) => n.x + n.w));
		const bottom = Math.max(...nodes.map((n) => n.y + n.h));
		x = Math.min(Math.max(x, left), right);
		y = Math.min(Math.max(y, top), bottom);
	}
	return { x: viewport.width / 2 - x, y: viewport.height / 2 - y };
}

export function hidden(nodes: Rect[], viewport: Frame): number {
	return nodes.filter(
		(n) =>
			n.x + n.w <= viewport.x ||
			n.x >= viewport.x + viewport.w ||
			n.y + n.h <= viewport.y ||
			n.y >= viewport.y + viewport.h
	).length;
}
