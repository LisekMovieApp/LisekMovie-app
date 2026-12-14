/**
 * Faza 38 — Lisek's mascot, drawn in code: a fox with a balloon backpack
 * (Flappy Fox) and a fox head (Długi Lis). Our own shapes, no images.
 */
import type { Skin } from './look';

/** The flying fox at (x, y), tilted by `tilt` radians; `t` animates the tail and balloon. */
export function drawFlyingFox(
	ctx: CanvasRenderingContext2D,
	x: number,
	y: number,
	tilt: number,
	t: number,
	s: Skin,
	kick: number,
	scale = 1
): void {
	ctx.save();
	ctx.translate(x, y);
	ctx.scale(scale, scale);

	// Balloon on a string, swaying behind.
	const sway = Math.sin(t * 0.004) * 3;
	ctx.strokeStyle = 'rgba(255,255,255,0.55)';
	ctx.lineWidth = 1.2;
	ctx.beginPath();
	ctx.moveTo(-6, -8);
	ctx.quadraticCurveTo(-14 + sway, -26, -12 + sway, -40);
	ctx.stroke();
	const bg = ctx.createRadialGradient(-16 + sway, -54, 2, -12 + sway, -50, 16);
	bg.addColorStop(0, '#fff1c2');
	bg.addColorStop(0.35, '#e9c25a');
	bg.addColorStop(1, '#a8842c');
	ctx.fillStyle = bg;
	ctx.beginPath();
	ctx.ellipse(-12 + sway, -52, 12, 14, 0, 0, Math.PI * 2);
	ctx.fill();
	ctx.fillStyle = '#a8842c';
	ctx.beginPath();
	ctx.moveTo(-14 + sway, -38);
	ctx.lineTo(-10 + sway, -38);
	ctx.lineTo(-12 + sway, -35);
	ctx.fill();

	ctx.rotate(tilt);

	// Tail: a bushy curve with a light tip, waving.
	const wave = Math.sin(t * 0.012) * 0.35;
	ctx.save();
	ctx.translate(-14, 2);
	ctx.rotate(-0.4 + wave);
	ctx.fillStyle = s.fur;
	ctx.beginPath();
	ctx.ellipse(-12, 0, 15, 6.5, 0, 0, Math.PI * 2);
	ctx.fill();
	ctx.fillStyle = s.tip;
	ctx.beginPath();
	ctx.ellipse(-24, 0, 5, 4.5, 0, 0, Math.PI * 2);
	ctx.fill();
	ctx.restore();

	// Backpack.
	ctx.fillStyle = '#5b4632';
	ctx.beginPath();
	ctx.roundRect(-13, -9, 10, 12, 3);
	ctx.fill();

	// Body.
	ctx.fillStyle = s.fur;
	ctx.beginPath();
	ctx.ellipse(0, 2, 15, 10, 0, 0, Math.PI * 2);
	ctx.fill();
	ctx.fillStyle = s.belly;
	ctx.beginPath();
	ctx.ellipse(4, 6, 8, 5, 0, 0, Math.PI * 2);
	ctx.fill();

	// Legs, kicking after a flap.
	ctx.strokeStyle = s.furDark;
	ctx.lineWidth = 3.2;
	ctx.lineCap = 'round';
	const k = kick * 0.9;
	ctx.beginPath();
	ctx.moveTo(-5, 9);
	ctx.lineTo(-8 - k * 4, 15 + k * 2);
	ctx.moveTo(5, 9);
	ctx.lineTo(4 + k * 3, 16 - k * 2);
	ctx.stroke();

	// Head.
	ctx.fillStyle = s.fur;
	ctx.beginPath();
	ctx.ellipse(13, -6, 9, 8, 0, 0, Math.PI * 2);
	ctx.fill();
	// Ears.
	for (const ex of [8, 15]) {
		ctx.fillStyle = s.fur;
		ctx.beginPath();
		ctx.moveTo(ex - 4, -11);
		ctx.lineTo(ex, -22);
		ctx.lineTo(ex + 4, -11);
		ctx.closePath();
		ctx.fill();
		ctx.fillStyle = s.furDark;
		ctx.beginPath();
		ctx.moveTo(ex - 2, -12);
		ctx.lineTo(ex, -18);
		ctx.lineTo(ex + 2, -12);
		ctx.closePath();
		ctx.fill();
	}
	// Snout with a light cheek.
	ctx.fillStyle = s.belly;
	ctx.beginPath();
	ctx.moveTo(16, -6);
	ctx.quadraticCurveTo(28, -4, 27, -1);
	ctx.quadraticCurveTo(20, 3, 13, 0);
	ctx.closePath();
	ctx.fill();
	ctx.fillStyle = '#1b1410';
	ctx.beginPath();
	ctx.arc(27, -2, 1.8, 0, Math.PI * 2);
	ctx.fill();
	// Eye.
	ctx.beginPath();
	ctx.arc(16, -8, 1.7, 0, Math.PI * 2);
	ctx.fill();
	ctx.fillStyle = '#fff';
	ctx.beginPath();
	ctx.arc(16.5, -8.6, 0.6, 0, Math.PI * 2);
	ctx.fill();

	ctx.restore();
}

/** The snake fox's head at (x, y) facing `angle`; `mood`: 0 calm, 1 eating, 2 crashed. */
export function drawFoxHead(
	ctx: CanvasRenderingContext2D,
	x: number,
	y: number,
	angle: number,
	size: number,
	s: Skin,
	mood: 0 | 1 | 2,
	mouth: number
): void {
	ctx.save();
	ctx.translate(x, y);
	ctx.rotate(angle);
	const r = size / 2;
	// Ears (behind the head, pointing back-up in its own frame).
	for (const side of [-1, 1]) {
		ctx.fillStyle = s.fur;
		ctx.beginPath();
		ctx.moveTo(-r * 0.2, side * r * 0.35);
		ctx.lineTo(-r * 0.95, side * r * 1.05);
		ctx.lineTo(-r * 0.6, side * r * 0.2);
		ctx.closePath();
		ctx.fill();
		ctx.fillStyle = s.furDark;
		ctx.beginPath();
		ctx.moveTo(-r * 0.35, side * r * 0.4);
		ctx.lineTo(-r * 0.8, side * r * 0.85);
		ctx.lineTo(-r * 0.6, side * r * 0.35);
		ctx.closePath();
		ctx.fill();
	}
	// Head.
	ctx.fillStyle = s.fur;
	ctx.beginPath();
	ctx.ellipse(0, 0, r * 0.85, r * 0.75, 0, 0, Math.PI * 2);
	ctx.fill();
	// Snout (opens towards food).
	ctx.fillStyle = s.belly;
	ctx.beginPath();
	ctx.moveTo(r * 0.1, -r * 0.45);
	ctx.quadraticCurveTo(r * 1.25, -r * 0.2 - mouth * r * 0.25, r * 1.15, 0);
	ctx.quadraticCurveTo(r * 1.25, r * 0.2 + mouth * r * 0.25, r * 0.1, r * 0.45);
	ctx.closePath();
	ctx.fill();
	if (mouth > 0.2) {
		ctx.fillStyle = '#5a1f1f';
		ctx.beginPath();
		ctx.ellipse(r * 0.85, 0, r * 0.22 * mouth, r * 0.12 * mouth + 0.5, 0, 0, Math.PI * 2);
		ctx.fill();
	}
	ctx.fillStyle = '#1b1410';
	ctx.beginPath();
	ctx.arc(r * 1.12, 0, r * 0.12, 0, Math.PI * 2);
	ctx.fill();
	// Eyes.
	for (const side of [-1, 1]) {
		const ex = r * 0.3;
		const ey = side * r * 0.32;
		if (mood === 2) {
			ctx.strokeStyle = '#1b1410';
			ctx.lineWidth = Math.max(1, r * 0.1);
			ctx.beginPath();
			ctx.moveTo(ex - r * 0.1, ey - r * 0.1);
			ctx.lineTo(ex + r * 0.1, ey + r * 0.1);
			ctx.moveTo(ex + r * 0.1, ey - r * 0.1);
			ctx.lineTo(ex - r * 0.1, ey + r * 0.1);
			ctx.stroke();
		} else if (mood === 1) {
			ctx.strokeStyle = '#1b1410';
			ctx.lineWidth = Math.max(1, r * 0.09);
			ctx.beginPath();
			ctx.arc(ex, ey, r * 0.11, Math.PI * 0.15, Math.PI * 0.85, true);
			ctx.stroke();
		} else {
			ctx.fillStyle = '#1b1410';
			ctx.beginPath();
			ctx.arc(ex, ey, r * 0.11, 0, Math.PI * 2);
			ctx.fill();
			ctx.fillStyle = '#fff';
			ctx.beginPath();
			ctx.arc(ex + r * 0.04, ey - r * 0.04, r * 0.04, 0, Math.PI * 2);
			ctx.fill();
		}
	}
	ctx.restore();
}
