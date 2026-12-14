/**
 * Faza 38 — the games' look: Lisek's palette, fox skins and board
 * themes (unlocked by achievements), and a colour-blind palette that
 * tells things apart by brightness and shape, not by red and green.
 */
export const GOLD = '#bda24d';

export interface Skin {
	fur: string;
	furDark: string;
	belly: string;
	tip: string;
}

export const SKINS: Record<string, Skin> = {
	rudy: { fur: '#e2763a', furDark: '#b5531f', belly: '#fff3e4', tip: '#ffffff' },
	polarny: { fur: '#e9eef5', furDark: '#b9c4d4', belly: '#ffffff', tip: '#cfe3ff' },
	srebrny: { fur: '#6f7480', furDark: '#41444c', belly: '#d9dce3', tip: '#f2f3f7' },
	zloty: { fur: '#d9b44a', furDark: '#a07f22', belly: '#fff6d6', tip: '#fffbe9' },
	jesienny: { fur: '#b8572a', furDark: '#7d3512', belly: '#f6d9b8', tip: '#ffe7c4' }
};

export const skin = (key: string): Skin => SKINS[key] ?? SKINS.rudy;

export interface Theme {
	sky: [string, string];
	far: string;
	mid: string;
	near: string;
	ground: string;
	groundTop: string;
	night: boolean;
	snow: boolean;
	leaves: string[];
}

export const THEMES: Record<string, Theme> = {
	las: {
		sky: ['#1b2a3d', '#46607a'],
		far: '#2b3a4c',
		mid: '#21312a',
		near: '#162219',
		ground: '#2a2016',
		groundTop: '#3f5c2a',
		night: false,
		snow: false,
		leaves: ['#7fa34a', '#c9a13b']
	},
	noc: {
		sky: ['#05070f', '#18213a'],
		far: '#121a2c',
		mid: '#0e1622',
		near: '#0a1018',
		ground: '#14100c',
		groundTop: '#1f2f22',
		night: true,
		snow: false,
		leaves: ['#46603a', '#6b6a3a']
	},
	zima: {
		sky: ['#20304a', '#8aa4c4'],
		far: '#5c6f88',
		mid: '#3a4b60',
		near: '#233040',
		ground: '#d9e4ef',
		groundTop: '#f4f8fc',
		night: false,
		snow: true,
		leaves: ['#ffffff', '#dbe8f5']
	},
	zlota_jesien: {
		sky: ['#2a1a1a', '#b4683a'],
		far: '#5a3a2c',
		mid: '#4a2a1c',
		near: '#2e1a12',
		ground: '#3a2414',
		groundTop: '#9a5a1c',
		night: false,
		snow: false,
		leaves: ['#e3a23a', '#c4552a', '#f2c64a']
	}
};

export const theme = (key: string): Theme => THEMES[key] ?? THEMES.las;

/** Colours of power-ups and treats; the colour-blind set differs in brightness. */
export function palette(colorblind: boolean) {
	return colorblind
		? {
				shield: '#4da3ff',
				slow: '#ffd23f',
				magnet: '#ffffff',
				good: '#4da3ff',
				bad: '#ffb000',
				outline: '#ffffff'
			}
		: {
				shield: '#4fb3ff',
				slow: '#b07cff',
				magnet: '#ff6a5a',
				good: '#7bd88f',
				bad: '#ff5a5a',
				outline: 'rgba(0,0,0,0.35)'
			};
}
