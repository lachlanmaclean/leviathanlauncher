// Runs the real launcher against a pretend release and account server on this PC.
//   npx tauri build --debug --no-bundle && node tests/e2e.mjs [folder for screenshots]
import { createServer } from "node:http";
import { spawn, execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "..");
const built = path.join(root, "src-tauri/target/debug/leviathan-launcher.exe");
const work = fs.mkdtempSync(path.join(os.tmpdir(), "lev-e2e-"));
const shots = process.argv[2] || work;
const data = path.join(work, "data"), app = path.join(work, "app");
fs.mkdirSync(app); fs.mkdirSync(shots, { recursive: true });
const exe = path.join(app, "leviathan-launcher.exe");
fs.copyFileSync(built, exe);

// A game zip, padded so that a download can be cut off half way.
const stage = path.join(work, "stage"); fs.mkdirSync(stage);
execFileSync(path.join(os.homedir(), ".cargo/bin/rustc.exe"), [path.join(root, "tests/fake_game.rs"), "-o", path.join(stage, "Leviathan Protocol.exe")]);
fs.writeFileSync(path.join(stage, "padding.bin"), Buffer.alloc(3_000_000, 7).map((v, i) => (i * 2654435761) >>> 24));
const zip = path.join(work, "game.zip");
execFileSync("powershell", ["-NoProfile", "-Command", `Compress-Archive -Path '${stage}\\*' -DestinationPath '${zip}'`]);

const files = { game: fs.readFileSync(zip) };
let releases = [], cut = false, ranges = [];
const sha = b => "sha256:" + createHash("sha256").update(b).digest("hex");
const server = createServer((req, res) => {
  const base = `http://127.0.0.1:${server.address().port}`;
  const json = (code, body) => { res.writeHead(code, { "content-type": "application/json" }); res.end(JSON.stringify(body)); };
  if (req.url.startsWith("/releases")) return json(200, releases.map(r => ({ ...r, assets: r.assets.map(([name, key, digest]) => ({ name, size: files[key].length, digest: digest || sha(files[key]), browser_download_url: `${base}/file/${key}` })) })));
  if (req.url.startsWith("/file/")) {
    const all = files[req.url.slice(6)];
    const from = Number(/bytes=(\d+)-/.exec(req.headers.range || "")?.[1] || 0);
    ranges.push(from);
    res.writeHead(from ? 206 : 200, { "content-length": all.length - from });
    if (cut) { cut = false; res.write(all.subarray(from, from + (all.length >> 1)), () => setTimeout(() => res.destroy(), 200)); return; }
    return res.end(all.subarray(from));
  }
  let body = ""; req.on("data", d => body += d); req.on("end", () => {
    if (req.url === "/session") return JSON.parse(body).password === "right" ? json(200, { token: "t0k", name: "Test Pilot" }) : json(401, {});
    if (req.url === "/ticket" && req.headers.authorization === "Bearer t0k") return json(200, { ticket: "ticket-123" });
    json(404, {});
  });
});
await new Promise(r => server.listen(0, "127.0.0.1", r));

const port = 9347;
const wait = ms => new Promise(r => setTimeout(r, ms));
let child;
function start(auth) {
  const base = `http://127.0.0.1:${server.address().port}`;
  child = spawn(exe, [], { env: { ...process.env, LEVIATHAN_LAUNCHER_DATA: data, LEVIATHAN_LAUNCHER_API: `${base}/releases`, LEVIATHAN_LAUNCHER_AWAY: "1",
    ...(auth ? { LEVIATHAN_AUTH_URL: base } : {}), WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`, WEBVIEW2_USER_DATA_FOLDER: path.join(work, "webview") }, stdio: "ignore" });
}
// Kills only what this test started: processes running from its own folder.
async function stop() {
  execFileSync("powershell", ["-NoProfile", "-Command", `Get-Process | Where-Object { $_.Path -like '${fs.realpathSync.native(work)}\\*' } | Stop-Process -Force`]);
  await wait(1500);
}
async function page() {
  for (let i = 0; i < 100; i++) {
    try {
      const target = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find(t => t.type === "page" && t.url.includes("tauri.localhost"));
      if (target) {
        const ws = new WebSocket(target.webSocketDebuggerUrl);
        await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no; });
        let id = 0; const pending = new Map();
        ws.onmessage = m => { const d = JSON.parse(m.data); pending.get(d.id)?.(d.result); };
        const send = (method, params) => new Promise(r => { pending.set(++id, r); ws.send(JSON.stringify({ id, method, params })); });
        return {
          js: async expression => (await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result.value,
          shot: async name => fs.writeFileSync(path.join(shots, name), Buffer.from((await send("Page.captureScreenshot", {})).data, "base64")),
          close: () => ws.close(),
        };
      }
    } catch {}
    await wait(200);
  }
  throw new Error("the launcher screen never appeared");
}
let failures = 0;
const check = (name, ok, extra = "") => { console.log(`${ok ? "ok  " : "FAIL"} ${name} ${ok ? "" : extra}`); if (!ok) failures++; };
async function until(p, expression, seconds = 30) {
  for (let i = 0; i < seconds * 10; i++) { if (await p.js(expression)) return true; await wait(100); }
  return false;
}
const action = `document.getElementById("action").textContent`;
const text = id => `document.getElementById("${id}").textContent`;

try {
  const game = v => ({ tag_name: v, name: "New orders", published_at: `2026-12-${v === "0.05" ? 23 : 24}`, body: "Updated ship surfaces.\n\n- Reflective hull\n- <img src=x onerror=alert(1)>",
    assets: [[`Leviathan-Protocol-${v}-Windows-x64.zip`, "game"]] });
  releases = [game("0.05")];
  start(false);
  let p = await page();
  check("offers install", await until(p, `${action} === "INSTALL"`), await p.js(action));
  check("login unavailable", await p.js(`${text("account")} === "LOGIN UNAVAILABLE" && document.getElementById("account").disabled`));
  check("release text stays text", await p.js(`document.querySelectorAll("#bulletin-body img").length === 0`));
  await p.shot("1-install.png");
  cut = true;
  await p.js(`document.getElementById("action").click()`);
  check("cut download stops", await until(p, `${text("stage")} === "STOPPED"`), await p.js(text("stage")));
  await p.js(`document.getElementById("action").click()`);
  check("installs and offers play", await until(p, `${action} === "PLAY"`), await p.js(text("detail")));
  check("carried on from the part file", ranges.at(-1) > 0, ranges.join());
  await p.shot("2-ready.png");
  await p.js(`document.getElementById("action").click()`);
  const ran = path.join(data, "game/ran.txt");
  await wait(1500);
  check("game starts without a ticket", fs.existsSync(ran) && fs.readFileSync(ran, "utf8") === "none");
  check("play returns after the game closes", await until(p, `${action} === "PLAY"`, 10));

  releases = [game("0.05"), game("0.06")];
  await p.js(`document.getElementById("refresh").click()`);
  check("offers update", await until(p, `${action} === "UPDATE"`), await p.js(action));
  releases[1].assets[0][2] = "sha256:" + "0".repeat(64);
  await p.js(`document.getElementById("refresh").click()`);
  await until(p, `${action} === "UPDATE"`);
  await p.js(`document.getElementById("action").click()`);
  check("damaged download refused", await until(p, `${text("detail")}.includes("damaged")`), await p.js(text("detail")));
  check("old build still playable", await p.js(`!document.getElementById("anyway").hidden`) && fs.readFileSync(path.join(data, "game/build.txt"), "utf8") === "0.05");
  delete releases[1].assets[0][2]; releases[1].assets[0].length = 2;
  await p.js(`document.getElementById("refresh").click()`);
  await until(p, `${action} === "UPDATE"`);
  await p.js(`document.getElementById("action").click()`);
  check("updates the game", await until(p, `${action} === "PLAY"`) && fs.readFileSync(path.join(data, "game/build.txt"), "utf8") === "0.06", await p.js(text("detail")));
  p.close(); await stop();

  releases = [];
  start(false); p = await page();
  check("plays with no releases listed", await until(p, `${action} === "PLAY"`), await p.js(action));
  p.close(); await stop();

  // Signing in, as it will work once there is an account server.
  releases = [game("0.06")];
  start(true); p = await page();
  await until(p, `${action} === "PLAY"`);
  await p.js(`document.getElementById("account").click()`);
  const submit = pass => p.js(`email.value="a@b.test"; password.value="${pass}"; document.querySelector("#login form").requestSubmit()`);
  await submit("wrong");
  check("wrong password said so", await until(p, `${text("login-error")} === "Wrong email or password"`), await p.js(text("login-error")));
  await submit("right");
  check("signed in", await until(p, `${text("account")}.startsWith("Test Pilot")`), await p.js(text("account")));
  fs.rmSync(ran, { force: true });
  await p.js(`document.getElementById("action").click()`);
  await wait(2000);
  check("game gets the ticket", fs.existsSync(ran) && fs.readFileSync(ran, "utf8") === "ticket-123");
  await until(p, `${action} === "PLAY"`, 10);
  await p.js(`document.getElementById("account").click()`);
  check("signs out", await until(p, `${text("account")} === "SIGN IN"`));
  p.close(); await stop();

  // The launcher updating itself: a broken one is rolled back, a good one takes over.
  const launcher = (key, v) => ({ tag_name: `launcher-${v}`, published_at: "2026-12-25", assets: [[`Leviathan-Launcher-${v}.exe`, key]] });
  const original = fs.readFileSync(exe);
  files.broken = fs.readFileSync(path.join(stage, "Leviathan Protocol.exe"));
  releases = [game("0.06"), launcher("broken", "9.0.0")];
  start(false); p = await page();
  check("broken launcher rolled back", await until(p, `${text("detail")}.includes("previous one was kept")`, 70), await p.js(text("detail")));
  check("original launcher back in place", fs.readFileSync(exe).equals(original));
  p.close(); await stop();
  start(false); p = await page();
  check("broken version not tried again", await until(p, `${action} === "PLAY"`), await p.js(action));
  p.close(); await stop();

  // The same program with bytes on the end, so the swap can be seen.
  files.good = Buffer.concat([original, Buffer.from("newer")]);
  releases = [game("0.06"), launcher("good", "9.1.0")];
  start(false);
  const first = child;
  for (let i = 0; i < 600 && first.exitCode === null; i++) await wait(100);
  check("old launcher closes after update", first.exitCode === 0, String(first.exitCode));
  check("new launcher in place", fs.readFileSync(exe).equals(files.good));
  p = await page();
  check("new launcher works", await until(p, `${action} === "PLAY"`), await p.js(action));
  await p.shot("3-after-self-update.png");
  p.close(); await stop();
  start(false); p = await page();
  await until(p, `${action} === "PLAY"`);
  check("previous copy tidied", !fs.existsSync(path.join(app, "leviathan-launcher.old")));
  p.close();
} catch (e) {
  console.log("FAIL", e.stack); failures++;
} finally {
  await stop(); server.close();
}
console.log(failures ? `${failures} failed` : "all passed");
process.exit(failures ? 1 : 0);
