// Opens the page in a browser without a window, and uses it like a visitor would.
//
// Usage: node web/test.mjs [FOLDER]        (after python -I web/build.py)
//
// The pictures go to FOLDER, by default to web/out/pictures. If Chrome or Edge is not where it usually is, the
// variable BROWSER can say where.
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { rm } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const BROWSERS = [
  process.env.BROWSER,
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
  "/usr/bin/google-chrome",
  "/usr/bin/chromium",
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
];
const page = pathToFileURL(join(HERE, "out/index.html")).href;
const folder = resolve(process.argv[2] ?? join(HERE, "out/pictures"));
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

// Talks to the browser. The messages are the ones of its developer tools.
async function open() {
  mkdirSync(folder, { recursive: true });
  const profile = mkdtempSync(join(folder, "profile-"));
  const options = ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run",
    "--disable-gpu", "--disable-extensions", "--disable-breakpad", "--disable-crash-reporter", "about:blank"];
  if (process.env.CI) options.unshift("--no-sandbox");
  const browser = spawn(BROWSERS.find((path) => path && existsSync(path)), options, { stdio: "ignore" });
  const ended = new Promise((done) => browser.on("exit", done));
  const port = join(profile, "DevToolsActivePort");
  for (let i = 0; i < 300 && !existsSync(port); i++) await sleep(100);
  await sleep(300);
  const address = `http://127.0.0.1:${readFileSync(port, "utf8").split("\n")[0].trim()}/json/new?about:blank`;
  const socket = new WebSocket((await (await fetch(address, { method: "PUT" })).json()).webSocketDebuggerUrl);
  await new Promise((done) => socket.addEventListener("open", done));

  const waiting = new Map();
  const problems = [];
  let count = 0;
  socket.addEventListener("message", ({ data }) => {
    const { id, method, params, result, error } = JSON.parse(data);
    if (id) error ? waiting.get(id)[1](new Error(error.message)) : waiting.get(id)[0](result);
    if (method === "Runtime.exceptionThrown") problems.push(params.exceptionDetails.exception?.description);
    if (method === "Log.entryAdded") problems.push(params.entry.text);
  });
  const send = (method, params = {}) => new Promise((...both) => {
    waiting.set(++count, both);
    socket.send(JSON.stringify({ id: count, method, params }));
  });
  return {
    send,
    problems,
    async run(code) {
      const { result, exceptionDetails } = await send("Runtime.evaluate",
        { expression: code, awaitPromise: true, returnByValue: true });
      if (exceptionDetails) throw new Error(exceptionDetails.exception?.description);
      return result.value;
    },
    async picture(name) {
      const { data } = await send("Page.captureScreenshot", { format: "png" });
      writeFileSync(join(folder, `${name}.png`), Buffer.from(data, "base64"));
    },
    look: (width, height, scheme, scale = 1) => Promise.all([
      send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile: width < 700 }),
      send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: scheme }] }),
    ]),
    async close() {
      send("Browser.close").catch(() => {});
      await Promise.race([ended, sleep(5000).then(() => browser.kill())]);
      // Unlike `rmSync`, this can also delete files that are only for reading. The browser makes some of these.
      await rm(profile, { recursive: true, force: true, maxRetries: 20, retryDelay: 200 });
    },
  };
}

const RESULTS = {
  "Words around it": { title: "Weekly report", author: "Ann", pages: 4 },
  "Quotes in a text": {
    review: 'The waiter said "one moment" and never came back.', stars: 2, place: 'Café "Zur Post", Vienna',
  },
  "Cut off": {
    products: [{ name: "Lamp", price: 24.9, tags: ["light", "desk"] }, { name: "Chair", price: 89, tags: ["wood", "kitch"] }],
  },
  "Python, not JSON": { name: "Ann", active: true, manager: null, scores: [1, 2, 3], city: "Kraków" },
  "Comments and commas": { price: 24.9, currency: "EUR", sizes: ["S", "M", "L"] },
  "Brackets and quotes missing": {
    name: "Ann", languages: ["Polish", "English"], address: { city: "Kraków", street: "Długa 5" }, newsletter: "yes",
  },
};

const text = (id) => `document.getElementById("${id}").textContent`;
const input = `document.getElementById("input")`;
const json = `JSON.parse(${text("output")})`;
const click = (name) => `[...document.querySelectorAll("button")].find((b) => b.textContent === "${name}").click()`;
const type = (words) => `${input}.value = ${JSON.stringify(words)}; ${input}.dispatchEvent(new Event("input"))`;

async function visit({ send, run, picture, look }, check) {
  await Promise.all(["Page.enable", "Runtime.enable", "Log.enable"].map((name) => send(name)));
  await look(1280, 800, "light");
  await send("Page.navigate", { url: page });
  for (let i = 0; i < 100 && !(await run(`document.getElementById("output")?.textContent`)); i++) await sleep(100);
  check("the first example", await run(json), RESULTS["Quotes in a text"]);
  await picture("light");
  await look(1280, 800, "dark");
  for (const [name, result] of Object.entries(RESULTS)) {
    await run(click(name));
    check(name, await run(json), result);
    await picture(name.replace(/\W+/g, "-").toLowerCase());
  }

  await run(click("Words around it"));
  await run(click("Play it as a stream"));
  check("the button can stop it", await run(text("play")), "Stop");
  await sleep(1700);
  await picture("playing");
  check("nobody can write while it plays", await run(`${input}.readOnly`), true);
  await run(click("Stop"));
  const all = await run(`${input}.value`);
  check("all of the text is back then", all.endsWith("anything else!"), true);
  await sleep(300);
  check("and it does not go on", await run(`${input}.value`), all);
  await run(click("Play it as a stream"));
  await sleep(300);
  await run(click("Cut off"));
  await sleep(300);
  check("another example ends it", await run(json), RESULTS["Cut off"]);
  await run(click("Play it as a stream"));
  for (let i = 0; i < 200 && (await run(text("play"))) === "Stop"; i++) await sleep(100);
  check("it comes to its end", await run(json), RESULTS["Cut off"]);

  await run(type('{"a": 1}'));
  check("valid JSON", await run(text("note")), "This is valid JSON, so nothing was changed.");
  await run(type("Hello, how are you?"));
  check("no JSON", await run(text("output")), "There is no JSON in it.");
  await run(type(""));
  check("nothing", await run(`${text("output")} + ${text("note")}`), "");
  await run(type('<img src=x onerror="alert(1)"> {"a": "<b>bold</b>",}'));
  check("no part of the text is a part of the page",
    await run(`[document.querySelectorAll("img, b").length, ${text("output")}]`), [0, '{ "a": "<b>bold</b>" }']);
  await run(type('{"a": "\\ud800", "b": "😀", "c": "zażółć", d: 1}'));
  check("other languages", await run(json), { a: "\ufffd", b: "😀", c: "zażółć", d: 1 });
  await run(type(`{"items": [${Array.from({ length: 3000 }, (_, i) => `{"id": ${i}, 'name': "item ${i}"}`).join(", ")}`));
  check("a long text", await run(`${json}.items.length`), 3000);
  await run(`location.hash = "#" + encodeURIComponent("{a: 'from a link'}")`);
  await sleep(200);
  check("a link with a text", await run(json), { a: "from a link" });

  await run(click("Python, not JSON"));
  await look(390, 664, "dark", 2);
  await sleep(200);
  await picture("phone");
  check("nothing is wider than a phone", await run("document.documentElement.scrollWidth"), 390);
}

const browser = await open();
let [count, wrong] = [0, 0];
try {
  await visit(browser, (what, is, expected) => {
    const isFine = JSON.stringify(is) === JSON.stringify(expected);
    count++;
    wrong += !isFine;
    console.log(isFine ? "fine " : "WRONG", what, isFine ? "" : `${JSON.stringify(is)} is not ${JSON.stringify(expected)}`);
  });
} finally {
  await browser.close();
}
for (const problem of browser.problems) console.log("a problem in the page:", problem);
console.log(`${count - wrong} of ${count} are fine`);
process.exitCode = wrong || browser.problems.length ? 1 : 0;
