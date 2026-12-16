// Faza 41: the achievements the server knows, as reactive state, so a
// leaderboard drawn before `/api/games/meta` answers recolours its badges
// (icon and tier) when the list arrives.
import type { Achievement } from '../engine/api';

export const known = $state<{ list: Achievement[] }>({ list: [] });
