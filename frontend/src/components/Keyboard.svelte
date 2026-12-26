<script>
  import { onMount } from 'svelte';
  import { PIANO_KEYS } from '../lib/music.js';
  import { createNoteTrack } from '../lib/note-track.js';

  export let sources;
  export let controls;
  export let lights;
  const { labels, binding } = controls;

  let canvas;
  let scroller;
  let keyboard;
  let noteTrack;

  $: noteTrack?.setSources(sources);

  onMount(() => {
    function centerKeyboard() {
      if (!scroller.clientWidth) return;
      scroller.scrollLeft = (scroller.scrollWidth - scroller.clientWidth) / 2;
      observer.disconnect();
    }
    const observer = typeof ResizeObserver === 'function' ? new ResizeObserver(centerKeyboard) : null;
    observer?.observe(scroller);
    noteTrack = createNoteTrack(canvas, keyboard, sources);
    return () => {
      observer?.disconnect();
      noteTrack?.destroy();
      noteTrack = undefined;
    };
  });
</script>

<div class="keyboard-scroll" bind:this={scroller} role="region" aria-label="88 键键盘, 在色条区横滑移动键盘" tabindex="0">
  <div class="keyboard-stage">
    <canvas class="note-canvas" bind:this={canvas} aria-hidden="true"></canvas>
    <div class="keyboard" bind:this={keyboard}>
      {#each PIANO_KEYS as key (key.note)}
        <button
          type="button"
          class="piano-key"
          class:white={!key.isBlack}
          class:black={key.isBlack}
          class:pressed={sources.has(key.note)}
          class:web={sources.get(key.note)?.source === 'web'}
          class:physical={sources.get(key.note)?.source === 'physical'}
          class:lights-unavailable={!lights}
          class:binding={$binding?.id === key.note}
          style={`--key-left: ${key.left}%; --key-width: ${key.width}%`}
          data-control-kind="key"
          data-note={key.note}
          aria-label={`${key.name}, MIDI ${key.note}${sources.has(key.note) ? ', 已按下' : ''}`}
          aria-pressed={sources.has(key.note)}
          title={`${key.name} / MIDI ${key.note} / ${$labels.get(key.note) ?? '右键绑定'}`}
          on:pointerdown={(event) => controls.pointerDown(event, 'key', key.note)}
          on:pointermove={controls.pointerMove}
          on:lostpointercapture={controls.pointerEnd}
          on:keydown={(event) => controls.keyboardDown(event, 'key', key.note)}
          on:keyup={(event) => controls.keyboardUp(event, 'key', key.note)}
          on:blur={() => controls.releaseKeyboard('key', key.note)}
          on:contextmenu={(event) => controls.bindShortcut(event, key.note, key.name)}
        >
          <span class="key-light" aria-hidden="true"></span>
          {#if $labels.has(key.note)}
            <span class="key-shortcut">{$labels.get(key.note)}</span>
          {/if}
          {#if key.label}
            <span class="key-note" aria-hidden="true">{key.label}</span>
          {/if}
        </button>
      {/each}
    </div>
  </div>
</div>
