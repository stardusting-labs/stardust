const APP_URL = "https://helloorbit.app/app";
const CHECK_TIMEOUT_MS = 8000;

const panel = document.querySelector(".panel");
const title = document.querySelector("#status-title");
const message = document.querySelector("#status-message");
const retry = document.querySelector("#retry");
const openBrowser = document.querySelector("#open-browser");

let activeController = null;

function setState(state) {
  const copy = {
    loading: {
      title: "Opening HelloOrbit",
      message: "Checking your connection.",
    },
    offline: {
      title: "You are offline",
      message: "Check your connection and try again. You can also open HelloOrbit in your browser.",
    },
    error: {
      title: "HelloOrbit did not open",
      message: "Try again, or open HelloOrbit in your browser.",
    },
  };

  document.body.dataset.state = state;
  panel.setAttribute("aria-busy", String(state === "loading"));
  title.textContent = copy[state].title;
  message.textContent = copy[state].message;
  retry.hidden = state === "loading";
  openBrowser.hidden = state === "loading";
}

async function openWorkspace() {
  if (activeController) {
    activeController.abort();
  }

  const controller = new AbortController();
  activeController = controller;
  setState("loading");
  const timeout = setTimeout(() => controller.abort(), CHECK_TIMEOUT_MS);

  try {
    // The browser hides the HTTP status of a no-cors response. Every HTTP
    // response, including 4xx and 5xx, counts as reachable. A status check
    // needs CORS support from the server.
    await fetch(APP_URL, {
      method: "HEAD",
      mode: "no-cors",
      cache: "no-store",
      signal: controller.signal,
    });
    window.location.replace(APP_URL);
  } catch {
    if (activeController === controller) {
      setState("offline");
    }
  } finally {
    clearTimeout(timeout);
  }
}

async function openInBrowser() {
  const invoke = window.__TAURI__?.core?.invoke;
  if (typeof invoke !== "function") {
    window.open(APP_URL, "_blank", "noopener,noreferrer");
    return;
  }

  try {
    const response = await invoke("mobile_bridge", {
      request: {
        type: "open_external_link",
        data: {
          url: APP_URL,
        },
      },
    });
    if (response?.type === "error") {
      setState("error");
    }
  } catch {
    setState("error");
  }
}

retry.addEventListener("click", openWorkspace);
openBrowser.addEventListener("click", openInBrowser);
window.addEventListener("online", () => {
  if (document.body.dataset.state === "offline") {
    openWorkspace();
  }
});

openWorkspace();