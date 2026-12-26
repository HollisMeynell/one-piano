export const FIRST_NOTE = 21;
export const LAST_NOTE = 108;
export const WHITE_KEY_COUNT = 52;

export const PEDALS = [
  { id: 'soft', label: '柔音' },
  { id: 'sostenuto', label: '持音' },
  { id: 'sustain', label: '延音' },
];

const PITCH_NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
const WHITE_PITCHES = new Set([0, 2, 4, 5, 7, 9, 11]);
const BLACK_SHIFTS = { 1: -0.07, 3: 0.07, 6: -0.1, 8: 0, 10: 0.1 };
const WHITE_WIDTH = 100 / WHITE_KEY_COUNT;

export function noteName(note) {
  const pitch = PITCH_NAMES[note % 12];
  return `${pitch}${Math.floor(note / 12) - 1}`;
}

function createKeys() {
  const keys = [];
  let whiteIndex = 0;

  for (let note = FIRST_NOTE; note <= LAST_NOTE; note += 1) {
    const pitch = note % 12;
    const name = noteName(note);
    const isBlack = !WHITE_PITCHES.has(pitch);

    if (isBlack) {
      keys.push({
        note,
        name,
        isBlack: true,
        label: '',
        left: (whiteIndex + BLACK_SHIFTS[pitch]) * WHITE_WIDTH,
        width: WHITE_WIDTH * 0.6,
      });
    } else {
      keys.push({
        note,
        name,
        isBlack: false,
        label: pitch === 0 || note === FIRST_NOTE || note === LAST_NOTE ? name : '',
        left: whiteIndex * WHITE_WIDTH,
        width: WHITE_WIDTH,
      });
      whiteIndex += 1;
    }
  }

  return keys;
}

export const PIANO_KEYS = createKeys();

export function isPlayableNote(note) {
  return Number.isInteger(note) && note >= FIRST_NOTE && note <= LAST_NOTE;
}

export function isPedal(pedal) {
  return PEDALS.some((item) => item.id === pedal);
}

export function emptyPianoState() {
  return { connected: false, lights: false, keys: new Map(), pedals: [] };
}

export function displaySources(items, localHeld) {
  const sources = new Map([...localHeld].map((id) => [id, 'web']));

  for (const item of items) {
    if (item.source === 'physical' || !sources.has(item.id)) {
      sources.set(item.id, item.source);
    }
  }

  return sources;
}
