/*
 * The little robots agents wear as their picture: the model, codes and the
 * robot an id draws live in `@boite/contracts` (`robots.ts`), shared with the
 * core; this file adds what only the screen needs. `RobotFace.svelte` draws them.
 */
import { clampRobot, parseRobot, ROBOT_PARTS, ROBOT_PASTEL, seededRobot, type Robot, type RobotFamily, type RobotNumberPart, type RobotPart } from '@boite/contracts';

export {
  encodeRobot, parseRobot, ROBOT_FAMILIES, ROBOT_PARTS, ROBOT_ROWS, seededRobot, shuffledRobot,
  type Robot, type RobotFamily, type RobotNumberPart, type RobotPart,
} from '@boite/contracts';

/** The color variable a robot wears. */
export function robotColor(robot: Pick<Robot, 'color'>): string {
  const color = robot.color % ROBOT_PARTS.color;
  return color < ROBOT_PASTEL ? `var(--jelly-${color + 1})` : `var(--robot-${color - ROBOT_PASTEL + 1})`;
}

/**
 * What an agent wears: its own robot, the robot its id draws when it chose
 * nothing, or null when it chose a short text (an emoji), which stays text.
 */
export function robotOf(id: string, avatar: string): Robot | null {
  const value = avatar.trim();
  if (!value) return seededRobot(id);
  return parseRobot(value);
}

/** One part changed, the others kept: every part fits every family. */
export function withPart(robot: Robot, part: RobotPart, value: number | RobotFamily): Robot {
  if (part === 'family') return clampRobot({ ...robot, family: value as RobotFamily });
  return clampRobot({ ...robot, [part]: value as number });
}

/** How many choices a picker row offers. */
export function choices(part: RobotNumberPart): number {
  return ROBOT_PARTS[part];
}

/** The agent's own avatar when it is one or two characters (an emoji, a letter), else the initials of its first two words. */
export function avatarText(name: string, avatar = ''): string {
  const own = avatar.trim();
  if (own && [...new Intl.Segmenter(undefined, { granularity: 'grapheme' }).segment(own)].length <= 2) return own;
  return name.trim().split(/\s+/).filter(Boolean).slice(0, 2).map(word => Array.from(word)[0]).join('').toUpperCase() || '?';
}

/** One of the eight series tints, the same for an id on every client. */
export function tintOf(id: string): string {
  let hash = 0;
  for (const c of id) hash = (hash * 31 + c.codePointAt(0)!) | 0;
  return `var(--series-${(Math.abs(hash) % 8) + 1})`;
}

/** The house creature: a plain jelly with round eyes and a smile, no hat or gear, in its own teal. */
export const HOUSE_BOT: Robot = { family: 'jelly', shape: 0, color: 6, eyes: 0, mouth: 1, top: 0, cheeks: 1, gear: 0 };
