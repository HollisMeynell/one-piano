import { get, writable } from 'svelte/store';
import { emptyPianoState, isPedal, isPlayableNote } from './music.js';
import { emptyPlaybackState, normalizePlayback } from './playback.js';
import { createSocket } from './socket.js';

export function createSession() {
  const connection = writable('connecting');
  const pianoState = writable(emptyPianoState());
  const receivedState = writable(false);
  const velocity = writable(80);
  const webKeys = writable(new Map());
  const webPedals = writable(new Set());
  const playback = writable(emptyPlaybackState());
  let socket;

  function setKey(note, down, hitVelocity) {
    if (!isPlayableNote(note)) return;
    const strength = down ? (hitVelocity ?? get(velocity)) : 0;
    let changed = false;
    webKeys.update((held) => {
      if (held.has(note) === down) return held;
      changed = true;
      const next = new Map(held);
      if (down) next.set(note, { source: 'web', velocity: strength });
      else next.delete(note);
      return next;
    });
    if (changed) socket?.send({ type: 'key', note, down, velocity: strength });
  }

  function setPedal(pedal, down) {
    if (!isPedal(pedal)) return;
    let changed = false;
    webPedals.update((held) => {
      if (held.has(pedal) === down) return held;
      changed = true;
      const next = new Set(held);
      if (down) next.add(pedal);
      else next.delete(pedal);
      return next;
    });
    if (changed) socket?.send({ type: 'pedal', pedal, down });
  }

  function releaseLocal(notify = true) {
    if (notify) {
      for (const note of get(webKeys).keys()) socket?.send({ type: 'key', note, down: false });
      for (const pedal of get(webPedals)) socket?.send({ type: 'pedal', pedal, down: false });
    }
    webKeys.set(new Map());
    webPedals.set(new Set());
  }

  function clearRemote() {
    releaseLocal(false);
    pianoState.set(emptyPianoState());
    playback.set(emptyPlaybackState());
    receivedState.set(false);
  }

  function acceptState(message) {
    if (
      message?.type !== 'state' ||
      typeof message.connected !== 'boolean' ||
      typeof message.lights !== 'boolean' ||
      !Array.isArray(message.keys) ||
      !Array.isArray(message.pedals)
    ) return;

    const keys = new Map();
    for (const key of message.keys) {
      if (!key || !isPlayableNote(key.note) || !['web', 'physical'].includes(key.source)) continue;
      if (key.source === 'physical' || !keys.has(key.note)) {
        keys.set(key.note, { source: key.source, velocity: key.velocity ?? 80 });
      }
    }

    const pedals = new Map();
    for (const pedal of message.pedals) {
      if (!pedal || !isPedal(pedal.pedal) || !['web', 'physical'].includes(pedal.source)) continue;
      if (pedal.source === 'physical' || !pedals.has(pedal.pedal)) {
        pedals.set(pedal.pedal, pedal.source);
      }
    }

    pianoState.set({
      connected: message.connected,
      lights: message.lights,
      recording: message.recording === true,
      keys,
      pedals: [...pedals].map(([pedal, source]) => ({ id: pedal, source })),
    });
    playback.set(normalizePlayback(message.playback));
    receivedState.set(true);
  }

  return {
    connection,
    pianoState,
    receivedState,
    webKeys,
    velocity,
    webPedals,
    playback,
    press(kind, id, hitVelocity) {
      if (kind === 'key') setKey(id, true, hitVelocity);
      else if (kind === 'pedal') setPedal(id, true);
    },
    release(kind, id) {
      if (kind === 'key') setKey(id, false);
      else if (kind === 'pedal') setPedal(id, false);
    },
    releaseLocal: () => releaseLocal(),
    applyImport(result) {
      playback.set({ ...emptyPlaybackState(), ...result, status: 'ready' });
    },
    playbackAction(action, params) {
      return socket?.send({ type: 'playback', action, ...params }) || false;
    },
    start() {
      if (socket) return;
      socket = createSocket({
        onMessage: acceptState,
        onStatus: (status) => connection.set(status),
        onOpen: clearRemote,
        onClose: clearRemote,
      });
    },
    stop() {
      releaseLocal();
      socket?.stop();
      socket = undefined;
    },
  };
}
