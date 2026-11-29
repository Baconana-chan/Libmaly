import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "preact/hooks";

export function F95LoginModal({ onClose, onSuccess }: { onClose: () => void; onSuccess: () => void }) {
  const [error, setError] = useState("");
  const [waiting, setWaiting] = useState(false);

  const finish = (ok: boolean) => {
    setWaiting(false);
    if (ok) {
      onSuccess();
      onClose();
    } else {
      setError("No F95zone session was received - try again.");
    }
  };

  useEffect(() => {
    // The backend emits this once it has copied the webview session into the scrapers' cookie jar.
    const unlisten = listen<boolean>("f95-login-state", (event) => finish(event.payload));
    return () => {
      unlisten.then((off) => off());
    };
  }, []);

  useEffect(() => {
    if (!waiting) return;
    // Fallback in case the event is missed (window reloaded, backend restarted).
    const timer = setInterval(async () => {
      try {
        if (await invoke<boolean>("f95_is_logged_in")) finish(true);
      } catch {
        /* transient network errors while polling are fine */
      }
    }, 2000);
    return () => clearInterval(timer);
  }, [waiting]);

  const startSignIn = async () => {
    setError("");
    setWaiting(true);
    try {
      await invoke("f95_open_login_window");
    } catch (e) {
      setWaiting(false);
      setError(String(e));
    }
  };

  const cancel = async () => {
    setWaiting(false);
    try {
      await invoke("f95_close_login_window");
    } catch {
      /* the window may already be gone */
    }
    onClose();
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center"
      style={{ background: "rgba(0,0,0,0.8)" }}
      onClick={(e) => { if (e.target === e.currentTarget) cancel(); }}>
      <div className="rounded-lg p-6 w-96 shadow-2xl" style={{ background: "var(--color-panel)", border: "1px solid var(--color-border)" }}>
        <div className="flex items-center gap-3 mb-4">
          <div className="w-8 h-8 rounded flex items-center justify-center font-bold text-sm"
            style={{ background: "var(--color-warning)", color: "var(--color-black-strong)" }}>F95</div>
          <h2 className="text-lg font-bold" style={{ color: "var(--color-white)" }}>Sign in to F95zone</h2>
        </div>
        <p className="text-xs mb-3" style={{ color: "var(--color-text-muted)" }}>
          Logging in allows fetching restricted metadata (adult content, spoilers, etc.).
        </p>
        <p className="text-xs mb-4" style={{ color: "var(--color-text-muted)" }}>
          F95zone now checks every sign-in with a browser challenge, which cannot be answered from a
          background request. Continue in the window that opens - your session is imported
          automatically as soon as you are signed in there.
        </p>
        {error && <p className="mt-2 text-xs" style={{ color: "var(--color-danger)" }}>{error}</p>}
        <div className="flex gap-3 justify-end mt-5">
          <button onClick={cancel}
            className="px-4 py-2 rounded text-sm"
            style={{ background: "var(--color-panel-2)", color: "var(--color-text-muted)", border: "1px solid var(--color-border)" }}>Cancel</button>
          <button onClick={startSignIn} disabled={waiting}
            className="px-5 py-2 rounded text-sm font-semibold disabled:opacity-50 flex items-center gap-2"
            style={{ background: "var(--color-warning)", color: "var(--color-black-strong)" }}>
            {waiting && <span className="w-3 h-3 rounded-full border-2 border-current border-t-transparent animate-spin" />}
            {waiting ? "Waiting for sign-in..." : "Open sign-in window"}
          </button>
        </div>
      </div>
    </div>
  );
}
