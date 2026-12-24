const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = id => document.getElementById(id);
let state = null, working = false, account = { available: false, name: null };

// Release text comes from outside, so it is only ever set as text.
function el(tag, text, cls) {
  const node = document.createElement(tag);
  node.textContent = text;
  if (cls) node.className = cls;
  return node;
}
function markdown(body) {
  return body.split(/\r?\n/).map(l => l.trim()).filter(Boolean).map(line => {
    const item = line.match(/^[-*+]\s+(.*)/);
    const text = (item ? item[1] : line.replace(/^#+\s*/, "")).replace(/\*\*|__|`/g, "");
    return el("p", text, item ? "item" : "");
  });
}
const mb = bytes => Math.round(bytes / 1048576).toLocaleString();

function bar(fraction) { $("fill").style.width = `${Math.round(fraction * 100)}%`; }
function footer(stage, detail = "", hint = "", fraction = 0) {
  $("stage").textContent = stage;
  $("detail").textContent = detail;
  $("hint").textContent = hint;
  bar(fraction);
}
function button(label, run) {
  $("action").textContent = label;
  $("action").disabled = !run;
  $("action").onclick = run || null;
}

function render() {
  const { installed, latest, error, playing, notes } = state;
  $("installed").textContent = installed || "NONE";
  $("latest").textContent = latest || "UNKNOWN";
  $("latest").className = latest && latest !== installed ? "amber" : "";
  $("graphics").textContent = state.graphics;
  $("launcher").textContent = state.launcher;
  $("folder").textContent = state.folder;
  $("repair").disabled = !latest || working || playing;

  const note = notes[0];
  $("bulletin-build").textContent = note ? `FLEET BULLETIN // BUILD ${note.build}` : "FLEET BULLETIN";
  $("bulletin-title").textContent = note ? note.title || `Build ${note.build}` : "No orders";
  $("bulletin-body").replaceChildren(...(note && note.body ? markdown(note.body) : [el("p", error || "No notes for this build.")]));
  $("notes-list").replaceChildren(...(notes.length ? notes.map(n => {
    const article = document.createElement("article");
    article.append(el("p", `BUILD ${n.build} // ${n.date}`, "eyebrow"), el("h3", n.title), ...markdown(n.body));
    article.className = "text";
    return article;
  }) : [el("p", "No patch notes available.")]));

  $("anyway").hidden = true;
  if (playing) { footer("GAME RUNNING", "", "Good hunting, pilot.", 1); button("RUNNING"); return; }
  if (latest && latest !== installed) {
    const verb = installed ? "UPDATE" : "DOWNLOAD";
    footer(installed ? `BUILD ${latest} AVAILABLE` : "GAME NOT INSTALLED", "", "");
    button(verb === "DOWNLOAD" ? "INSTALL" : verb, updateGame);
    offerOld();
  } else if (installed) {
    footer(error ? "OFFLINE" : "READY TO DEPLOY", error || `Build ${installed}`, "Standing by.", 1);
    button("PLAY", play);
  } else {
    footer("CANNOT DOWNLOAD", error || "No game release has been published yet.");
    button("RETRY", refresh);
  }
}

// An update that will not download must not lock a player out of the build they have.
function offerOld() {
  if (!state.installed) return;
  $("anyway").hidden = false;
  $("anyway").textContent = `Play build ${state.installed} without updating`;
}

function failed(message) {
  render();
  $("stage").textContent = "STOPPED";
  $("detail").textContent = String(message);
}

async function updateGame() {
  working = true;
  $("anyway").hidden = true;
  $("repair").disabled = true;
  button("UPDATING");
  footer(`DOWNLOADING BUILD ${state.latest}`, "", "Stand by, pilot.");
  try {
    await invoke("update_game");
    working = false;
    await refresh();
  } catch (e) {
    working = false;
    failed(e);
  }
}

async function play() {
  button("STARTING");
  $("anyway").hidden = true;
  try {
    await invoke("play");
    state.playing = true;
    render();
  } catch (e) {
    failed(e);
  }
}

async function refresh() {
  if (working) return;
  button("CHECKING");
  footer("CONTACTING FLEET");
  invoke("server_online").then(up => {
    $("server").textContent = up ? "ONLINE" : "OFFLINE";
    $("server").className = up ? "cyan" : "red";
  });
  state = await invoke("status");
  // The launcher comes first, so a fix to it reaches players before the next game build.
  if (state.launcher_update && !state.playing) {
    working = true;
    button("UPDATING");
    footer(`UPDATING LAUNCHER TO ${state.launcher_update}`, "", "It will restart itself.");
    try {
      await invoke("update_launcher");
      return;
    } catch (e) {
      working = false;
      failed(e);
      return;
    }
  }
  render();
}

function showAccount() {
  const b = $("account");
  b.disabled = !account.available;
  b.textContent = !account.available ? "LOGIN UNAVAILABLE" : account.name ? `${account.name} · SIGN OUT` : "SIGN IN";
}

$("account").onclick = async () => {
  if (account.name) {
    await invoke("sign_out");
    account.name = null;
    showAccount();
  } else {
    $("login-error").textContent = "";
    $("login").showModal();
  }
};
$("cancel").onclick = () => $("login").close();
$("login").querySelector("form").onsubmit = async event => {
  event.preventDefault();
  $("submit").disabled = true;
  try {
    account.name = await invoke("sign_in", { email: $("email").value, password: $("password").value });
    $("login").close();
    showAccount();
  } catch (e) {
    $("login-error").textContent = String(e);
  }
  $("password").value = "";
  $("submit").disabled = false;
};

for (const tab of document.querySelectorAll("nav button")) {
  tab.onclick = () => {
    for (const other of document.querySelectorAll("nav button")) other.classList.toggle("on", other === tab);
    for (const page of document.querySelectorAll(".tab")) page.hidden = page.id !== tab.dataset.tab;
  };
}
$("anyway").onclick = play;
$("open").onclick = () => invoke("open_folder");
$("repair").onclick = () => { document.querySelector('[data-tab="deploy"]').click(); updateGame(); };
$("refresh").onclick = () => { document.querySelector('[data-tab="deploy"]').click(); refresh(); };
document.addEventListener("contextmenu", e => e.preventDefault());

listen("progress", ({ payload: { stage, done, total } }) => {
  const names = { download: `DOWNLOADING BUILD ${state.latest}`, install: `INSTALLING BUILD ${state.latest}`, launcher: "UPDATING LAUNCHER" };
  $("stage").textContent = names[stage];
  $("detail").textContent = `${mb(done)} MB of ${mb(total)} MB`;
  bar(total ? done / total : 0);
});
listen("game-closed", () => refresh());

(async () => {
  account = await invoke("account");
  showAccount();
  await invoke("ui_ready");
  await refresh();
})();
