export function createSocket({ onMessage, onStatus, onOpen, onClose }) {
  let socket = null;
  let reconnectTimer = null;
  let attempts = 0;
  let everConnected = false;
  let stopped = false;

  const url = new URL('/ws', window.location.href);
  url.protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';

  function clearReconnect() {
    if (reconnectTimer !== null) {
      window.clearTimeout(reconnectTimer);
      reconnectTimer = null;
    }
  }

  function reconnectLater() {
    if (stopped) return;

    onStatus('reconnecting');
    const delay = Math.min(500 * 2 ** Math.min(attempts, 4), 5000);
    attempts += 1;
    reconnectTimer = window.setTimeout(() => {
      reconnectTimer = null;
      connect();
    }, delay);
  }

  function connect() {
    if (stopped) return;
    if (socket && (socket.readyState === WebSocket.OPEN || socket.readyState === WebSocket.CONNECTING)) {
      return;
    }

    clearReconnect();
    onStatus(everConnected ? 'reconnecting' : 'connecting');

    let current;
    try {
      current = new WebSocket(url);
    } catch {
      reconnectLater();
      return;
    }

    socket = current;
    current.addEventListener('open', () => {
      if (stopped || socket !== current) {
        current.close();
        return;
      }
      attempts = 0;
      everConnected = true;
      onStatus('connected');
      onOpen();
    });

    current.addEventListener('message', (event) => {
      if (stopped || socket !== current || typeof event.data !== 'string') return;
      try {
        onMessage(JSON.parse(event.data));
      } catch {
        // 忽略无效 JSON, 完整状态会在下一次广播恢复.
      }
    });

    current.addEventListener('close', () => {
      if (socket !== current) return;
      socket = null;
      onClose();
      if (!stopped) reconnectLater();
    });

    current.addEventListener('error', () => current.close());
  }

  connect();

  return {
    send(message) {
      if (socket?.readyState !== WebSocket.OPEN) return false;
      try {
        socket.send(JSON.stringify(message));
        return true;
      } catch {
        socket.close();
        return false;
      }
    },
    stop() {
      stopped = true;
      clearReconnect();
      const current = socket;
      socket = null;
      current?.close();
    },
  };
}
