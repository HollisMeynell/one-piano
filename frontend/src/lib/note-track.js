const HUES = { web: [412, 337, 283], physical: [143, 195, 256] };
const PIXELS_PER_MS = 0.064;

function barColor(source, ratio) {
  const [soft, middle, strong] = HUES[source];
  const progress = ratio <= 0.4 ? ratio * 2 : 0.8 + (ratio - 0.4) / 3;
  const strength = progress * 2 - 1;
  const hue = middle + Math.abs(strength) * ((strength < 0 ? soft : strong) - middle);
  return `hsl(${hue} 93% ${60 + strength * 6}%)`;
}

export function velocityGradient(source) {
  const colors = [0, 25, 40, 100].map((percent) => `${barColor(source, percent / 100)} ${percent}%`);
  return `linear-gradient(to right in hsl, ${colors.join(', ')})`;
}

export function createNoteTrack(canvas, keyboard, initialSources) {
  const context = canvas.getContext('2d');
  const keyElements = [...keyboard.querySelectorAll('[data-note]')];
  const keyPositions = new Map();
  const held = new Map();
  let released = [];
  let width = 0;
  let height = 0;
  let frame = 0;
  let destroyed = false;

  function drawBar(note, color, top, bottom, alpha) {
    const position = keyPositions.get(note);
    if (!position || position.width <= 0) return;

    const barHeight = Math.max(2, bottom - top);
    const radius = Math.min(3, position.width / 2, barHeight / 2);
    context.globalAlpha = alpha;
    context.fillStyle = color;
    context.beginPath();
    context.roundRect(position.x, bottom - barHeight, position.width, barHeight, radius);
    context.fill();
  }

  function draw(now) {
    context.clearRect(0, 0, width, height);
    context.globalAlpha = 1;
    context.strokeStyle = '#ffffff16';
    context.lineWidth = 1;
    context.beginPath();
    context.moveTo(0, height - 0.5);
    context.lineTo(width, height - 0.5);
    context.stroke();

    for (const [note, active] of held) {
      const duration = Math.max(0, now - active.startedAt);
      drawBar(note, active.color, height - duration * PIXELS_PER_MS, height, 1);
    }

    released = released.filter((block) => {
      const distance = Math.max(0, now - block.releasedAt) * PIXELS_PER_MS;
      const blockHeight = Math.max(2, block.durationMs * PIXELS_PER_MS);
      const bottom = height - distance;
      if (bottom <= 0) return false;
      drawBar(block.note, block.color, bottom - blockHeight, bottom, 0.82);
      return true;
    });
    context.globalAlpha = 1;

    if (!destroyed && (held.size > 0 || released.length > 0) && frame === 0) {
      frame = requestAnimationFrame(tick);
    }
  }

  function tick(now) {
    frame = 0;
    draw(now);
  }

  function resize() {
    if (destroyed) return;
    const canvasRect = canvas.getBoundingClientRect();
    const ratio = window.devicePixelRatio || 1;
    width = canvasRect.width;
    height = canvasRect.height;
    canvas.width = Math.max(1, Math.round(width * ratio));
    canvas.height = Math.max(1, Math.round(height * ratio));
    context.setTransform(ratio, 0, 0, ratio, 0, 0);

    keyPositions.clear();
    for (const element of keyElements) {
      const rect = element.getBoundingClientRect();
      keyPositions.set(Number(element.dataset.note), {
        x: rect.left - canvasRect.left,
        width: rect.width,
      });
    }
    draw(performance.now());
  }

  function setSources(sources) {
    if (destroyed) return;
    const now = performance.now();
    let changed = false;

    for (const [note, active] of held) {
      if (!sources.has(note)) {
        released.push({
          note,
          color: active.color,
          durationMs: now - active.startedAt,
          releasedAt: now,
        });
        held.delete(note);
        changed = true;
      }
    }

    for (const [note, { source, velocity }] of sources) {
      const active = held.get(note);
      if (active?.source === source && active.velocity === velocity) continue;
      const color = barColor(source, (velocity - 1) / 126);
      held.set(note, { startedAt: active?.startedAt ?? now, source, velocity, color });
      changed = true;
    }

    if (changed && frame === 0) frame = requestAnimationFrame(tick);
  }

  const observer = typeof ResizeObserver === 'function' ? new ResizeObserver(resize) : null;
  observer?.observe(canvas);
  observer?.observe(keyboard);
  window.addEventListener('resize', resize);
  resize();
  setSources(initialSources);

  return {
    setSources,
    destroy() {
      destroyed = true;
      cancelAnimationFrame(frame);
      observer?.disconnect();
      window.removeEventListener('resize', resize);
      held.clear();
      released = [];
      context.clearRect(0, 0, width, height);
    },
  };
}
