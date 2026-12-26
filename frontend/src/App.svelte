<script>
  import { onMount } from 'svelte';
  import Keyboard from './components/Keyboard.svelte';
  import Pedals from './components/Pedals.svelte';
  import PlaybackPanel from './components/PlaybackPanel.svelte';
  import Status from './components/Status.svelte';
  import Velocity from './components/Velocity.svelte';
  import { createControls } from './lib/input.js';
  import { displaySources } from './lib/music.js';
  import { createSession } from './lib/session.js';

  const session = createSession();
  const { connection, pianoState, receivedState, webKeys, webPedals, playback, velocity } = session;
  const controls = createControls({
    onPress: session.press,
    onRelease: session.release,
    onReset: session.releaseLocal,
  });

  $: keySources = new Map([...$webKeys, ...$pianoState.keys]);
  $: pedalSources = displaySources($pianoState.pedals, $webPedals);
  $: syncNote = $connection !== 'connected'
    ? '正在连接后端, 网页按键已释放.'
    : !$receivedState
      ? '等待后端同步状态.'
      : !$pianoState.connected
        ? '未连接钢琴时, 网页按键仍可同步.'
        : !$pianoState.lights
          ? '硬件灯不可用, 网页按键仍可同步.'
          : '';

  onMount(() => {
    session.start();
    controls.listen();
    return () => {
      controls.destroy();
      session.stop();
    };
  });
</script>

<svelte:head>
  <title>钢琴同步</title>
</svelte:head>

<div class="rotate-prompt">请将手机横屏使用</div>
<main class="app-shell">
  <header class="page-header">
    <div class="page-title">
      <h1>钢琴同步</h1>
      <p>按住琴键或踏板, 松开停止.</p>
    </div>
    <Status connection={$connection} state={$pianoState} received={$receivedState} />
  </header>

  <PlaybackPanel
    playback={$playback}
    recording={$pianoState.recording}
    connection={$connection}
    received={$receivedState}
    onImport={session.applyImport}
    onAction={session.playbackAction}
  />

  <section class="instrument" aria-label="钢琴键盘与踏板">
    <div class="instrument-heading">
      <h2>键盘</h2>
      <div class="keyboard-meta">
        <span class="note-range">A0 - C8</span>
        <div class="color-legend" aria-label="网页红色, 实体蓝色">
          <span><i class="legend-dot web-dot" aria-hidden="true"></i>网页</span>
          <span><i class="legend-dot physical-dot" aria-hidden="true"></i>实体</span>
        </div>
      </div>
    </div>

    <Keyboard sources={keySources} {controls} lights={$receivedState && $pianoState.lights} />

    <div class="instrument-bottom">
      <Pedals sources={pedalSources} {controls} />
      <Velocity bind:value={$velocity} />
      <div class="activity">
        <span class="activity-label">当前按下</span>
        <div class="activity-values">
          <span><strong>{keySources.size}</strong> 键</span>
          <span class="activity-divider" aria-hidden="true">/</span>
          <span><strong>{pedalSources.size}</strong> 踏板</span>
        </div>
        {#if syncNote}
          <p class="sync-note" class:warning={$connection !== 'connected'} aria-live="polite">{syncNote}</p>
        {/if}
      </div>
    </div>
  </section>
</main>
