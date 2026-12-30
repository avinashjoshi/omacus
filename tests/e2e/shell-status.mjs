export function shellStatus() {
  const worker = navigator.serviceWorker?.controller;
  if (!worker) return "no-worker";
  if (worker.state !== "activated") return worker.state;
  return new Promise((resolve) => {
    const channel = new MessageChannel();
    const timer = setTimeout(() => resolve("no-reply"), 1000);
    channel.port1.onmessage = (event) => {
      clearTimeout(timer);
      const data = event.data || {};
      if (data.ready === true) resolve("ready");
      else resolve("missing " + (data.missing || []).join(" "));
    };
    worker.postMessage({ type: "shell-status" }, [channel.port2]);
  });
}
