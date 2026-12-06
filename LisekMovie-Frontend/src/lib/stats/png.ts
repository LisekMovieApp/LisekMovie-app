/**
 * Faza 35 — saving a chart (an inline SVG) as a PNG: the SVG is drawn on
 * a canvas at twice its size on the page's dark background, with the
 * card's title above it.
 */
import { saveBlob } from './api';

export function slug(text: string): string {
	return (
		text
			.toLowerCase()
			.normalize('NFD')
			.replace(/[̀-ͯ]/g, '')
			.replaceAll('ł', 'l')
			.replace(/[^a-z0-9]+/g, '-')
			.replace(/^-|-$/g, '')
			.slice(0, 60) || 'wykres'
	);
}

/** Inlines the computed colours the SVG uses through CSS (currentColor, classes). */
function standalone(svg: SVGSVGElement): string {
	const copy = svg.cloneNode(true) as SVGSVGElement;
	const source = svg.querySelectorAll('*');
	const target = copy.querySelectorAll('*');
	source.forEach((el, i) => {
		const style = getComputedStyle(el);
		const out = target[i] as SVGElement;
		for (const prop of [
			'fill',
			'stroke',
			'opacity',
			'font-size',
			'font-family',
			'font-weight',
			'stroke-width',
			'stroke-dasharray'
		]) {
			const value = style.getPropertyValue(prop);
			if (value) out.style.setProperty(prop, value);
		}
	});
	const box = svg.getBoundingClientRect();
	copy.setAttribute('width', String(Math.round(box.width)));
	copy.setAttribute('height', String(Math.round(box.height)));
	copy.setAttribute('xmlns', 'http://www.w3.org/2000/svg');
	return new XMLSerializer().serializeToString(copy);
}

export async function svgToPng(svg: SVGSVGElement, title: string): Promise<void> {
	const box = svg.getBoundingClientRect();
	const scale = 2;
	const header = 40;
	const data = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(standalone(svg))}`;
	const image = new Image();
	await new Promise<void>((resolve, reject) => {
		image.onload = () => resolve();
		image.onerror = () => reject(new Error('svg_render_failed'));
		image.src = data;
	});
	const canvas = document.createElement('canvas');
	canvas.width = Math.round(box.width * scale);
	canvas.height = Math.round((box.height + header) * scale);
	const ctx = canvas.getContext('2d');
	if (!ctx) return;
	ctx.scale(scale, scale);
	ctx.fillStyle = '#111111';
	ctx.fillRect(0, 0, box.width, box.height + header);
	ctx.fillStyle = '#f5f5f5';
	ctx.font = '600 15px system-ui, sans-serif';
	ctx.fillText(title, 12, 26);
	ctx.drawImage(image, 0, header, box.width, box.height);
	const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, 'image/png'));
	if (blob) saveBlob(blob, `${slug(title)}.png`);
}
