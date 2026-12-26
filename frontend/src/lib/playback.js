export const PLAYBACK_LABELS = {
  empty: '',
  ready: '待播放',
  playing: '播放中',
  paused: '已暂停',
  finished: '已完成',
};

export function emptyPlaybackState() {
  return { title: '', status: 'empty', positionMs: 0, durationMs: 0, speedPercent: 100, loopRange: null };
}

export function normalizePlayback(value) {
  if (
    !value ||
    typeof value.title !== 'string' ||
    !Object.hasOwn(PLAYBACK_LABELS, value.status) ||
    !Number.isFinite(value.positionMs) ||
    !Number.isFinite(value.durationMs)
  ) return emptyPlaybackState();

  return {
    title: value.title,
    status: value.status,
    positionMs: Math.max(0, value.positionMs),
    durationMs: Math.max(0, value.durationMs),
    speedPercent: value.speedPercent || 100,
    loopRange: value.loopRange ?? null,
  };
}

export function formatTime(milliseconds) {
  const seconds = Math.floor(Math.max(0, milliseconds) / 1000);
  const minutes = Math.floor(seconds / 60);
  return `${String(minutes).padStart(2, '0')}:${String(seconds % 60).padStart(2, '0')}`;
}

export function importErrorText(responseText) {
  let message = responseText.trim();
  try {
    const payload = JSON.parse(message);
    if (typeof payload?.error === 'string') message = payload.error;
  } catch {}
  return message || '导入失败, 请重试.';
}
