// A stand-in for Claude Code on a machine of the rig's pair (`just rig up
// --pair`, docs/development.md §5): no model, no account, no cost. What
// ccdash calls (`--bg`, `stop`, `rm`, `agents`, the models question)
// behaves as Claude Code 2.1.354 did when it was tried on two machines
// (2026-12-25), as far as a restart depends on it:
//
// - a job is `jobs/<short>/state.json`, its process `sessions/<pid>.json`,
//   its conversation `projects/<cwd>/<id>.jsonl`, under CLAUDE_CONFIG_DIR;
// - `--bg --resume ID` goes on under the id; with other options, or while
//   it runs, as a copy under a new one when the job is still listed;
// - without a prompt it waits for one;
// - `stop` ends the process and keeps the job, `rm` forgets the job and
//   keeps the conversation.
//
// A session answers each prompt with where and on what it runs and with
// the prompts before, which it knows from its transcript alone, and writes
// a line to `log.md` in its project. In a prompt, `work N` keeps it at
// work for N seconds; `RIG_FAIL=start` in the machine's `env` file makes
// `--bg` fail.

import { spawn, spawnSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import fs from "node:fs";
import path from "node:path";

const {
  CLAUDE_CONFIG_DIR: home,
  RIG_HOST: host,
  RIG_CCDASH: ccdash,
} = process.env;
const LABELS = { opus: "Opus 5.6", haiku: "Haiku 5.5", sonnet: "Sonnet 5.6" };
const FULL = {
  opus: "claude-opus-5-6",
  haiku: "claude-haiku-5-5",
  sonnet: "claude-sonnet-5-6",
};

const fail = (why) => {
  console.error(why);
  process.exit(1);
};
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const read = (file) => {
  try {
    return JSON.parse(fs.readFileSync(file, "utf8"));
  } catch {
    return null;
  }
};
const list = (dir) => {
  try {
    return fs
      .readdirSync(path.join(home, dir))
      .map((name) => path.join(home, dir, name));
  } catch {
    return [];
  }
};
const jobFile = (short) => path.join(home, "jobs", short, "state.json");
const save = (job) => {
  fs.mkdirSync(path.dirname(jobFile(job.short)), { recursive: true });
  fs.writeFileSync(jobFile(job.short), JSON.stringify(job));
};
const alive = (pid) => {
  try {
    return Boolean(pid) && process.kill(pid, 0);
  } catch {
    return false;
  }
};
/** The pid that runs session `id`, by the registry. */
const runs = (id) =>
  list("sessions")
    .map(read)
    .find((s) => s?.sessionId === id && alive(s.pid))?.pid;
const transcripts = (id) =>
  list("projects")
    .map((dir) => path.join(dir, `${id}.jsonl`))
    .filter((file) => fs.existsSync(file));

function options(argv) {
  const o = { prompt: "" };
  for (let i = 0; i < argv.length; i++) {
    const [flag, own] =
      argv[i].match(/^(--[a-z-]+)(?:=(.*))?$/s)?.slice(1) ?? [];
    if (argv[i] === "--") {
      o.prompt = argv.slice(i + 1).join(" ");
      break;
    }
    if (flag === "--bg") continue;
    if (!flag) fail(`unexpected argument ${argv[i]}`);
    o[flag.slice(2)] = own ?? argv[++i];
  }
  return o;
}

function background(argv) {
  const o = options(argv);
  if (process.env.RIG_FAIL === "start")
    fail("claude: this machine starts nothing (RIG_FAIL)");
  const changes = [
    "name",
    "model",
    "effort",
    "permission-mode",
    "settings",
  ].some((k) => o[k]);
  let id = randomUUID();
  let was = null;
  if (o.resume) {
    const from = o.resume.endsWith(".jsonl")
      ? path.basename(o.resume, ".jsonl")
      : o.resume;
    const [file] = transcripts(from);
    if (!file) fail(`No conversation found with session ID: ${from}`);
    was = read(jobFile(from.slice(0, 8)));
    if ((was && changes) || runs(from) || o.resume !== from) {
      fs.copyFileSync(file, path.join(path.dirname(file), `${id}.jsonl`));
      console.log(
        "note: the background job keeps its own saved options; started a copy",
      );
    } else {
      id = from;
    }
  } else if (!o.prompt) {
    fail("claude --bg needs a prompt");
  }
  const kept = was && !changes ? was : {};
  const job = {
    ...kept,
    id,
    short: id.slice(0, 8),
    cwd: process.cwd(),
    name: o.name ?? kept.name ?? (o.prompt.slice(0, 40) || "A session"),
    titled: Boolean(o.name) || Boolean(kept.titled),
    model: o.model ?? kept.model ?? "opus",
    effort: o.effort ?? kept.effort ?? "high",
    mode: o["permission-mode"] ?? kept.mode ?? "default",
    env: o.settings ? (read(o.settings)?.env ?? {}) : (kept.env ?? {}),
    resumed: Boolean(o.resume),
    prompt: o.prompt,
    state: o.prompt ? "working" : "blocked",
    startedAt: Date.now(),
  };
  save(job);
  spawn(process.execPath, [process.argv[1], "run", job.short], {
    detached: true,
    stdio: "ignore",
    cwd: job.cwd,
    env: { ...process.env, ...job.env },
  }).unref();
  console.log(
    `backgrounded · ${job.short}${o.prompt ? "" : " (idle — send a prompt to start)"}`,
  );
}

/** The process of a job, until it is stopped. */
async function run(short) {
  const job = read(jobFile(short));
  const id = job.id;
  const model = FULL[job.model] ?? job.model;
  const label =
    LABELS[job.model] ?? Object.entries(FULL).find(([, f]) => f === model)?.[0];
  const registry = path.join(home, "sessions", `${process.pid}.json`);
  fs.mkdirSync(path.dirname(registry), { recursive: true });
  fs.writeFileSync(
    registry,
    JSON.stringify({ pid: process.pid, sessionId: id, cwd: job.cwd }),
  );
  const [found] = transcripts(id);
  const file =
    found ??
    path.join(
      home,
      "projects",
      job.cwd.replace(/[^A-Za-z0-9]/g, "-"),
      `${id}.jsonl`,
    );
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const write = (line) => fs.appendFileSync(file, `${JSON.stringify(line)}\n`);
  const tell = (cmd, payload) =>
    spawnSync(ccdash, [cmd], {
      input: JSON.stringify({
        session_id: id,
        cwd: job.cwd,
        transcript_path: file,
        ...payload,
      }),
      env: { ...process.env, CLAUDE_PID: String(process.pid) },
      encoding: "utf8",
    });
  const hook = (name, more = {}) =>
    tell("emit", { hook_event_name: name, permission_mode: job.mode, ...more });
  const keep = (more) => save(Object.assign(job, read(jobFile(short)), more));
  const status = () =>
    tell("tee", {
      session_name: job.name,
      model: { id: model, display_name: LABELS[label] ?? label ?? model },
      effort: { level: job.effort },
      cost: {
        total_cost_usd: 0.01,
        total_lines_added: 1,
        total_lines_removed: 0,
      },
      context_window: { used_percentage: 7 },
    });

  let over = false;
  process.on("SIGTERM", () => {
    over = true;
    hook("SessionEnd", { reason: "other" });
    fs.rmSync(registry, { force: true });
    // NOTE: as Claude Code has it: cut off in a turn is `stopped`, after one it stays `done`
    if (fs.existsSync(jobFile(short)))
      keep({ state: job.state === "working" ? "stopped" : job.state });
    process.exit(0);
  });

  hook("SessionStart", { source: job.resumed ? "resume" : "startup", model });
  status();
  if (job.prompt) {
    const before = fs.existsSync(file)
      ? fs
          .readFileSync(file, "utf8")
          .split("\n")
          .filter(Boolean)
          .map((line) => JSON.parse(line))
          .filter((l) => l.type === "user")
          .map((l) => l.message.content)
      : [];
    const answer = hook("UserPromptSubmit", { prompt: job.prompt }).stdout;
    if (answer.includes('"decision":"block"')) {
      keep({ state: "blocked", refused: answer });
      setInterval(() => {}, 1 << 30);
      return;
    }
    write({
      type: "user",
      sessionId: id,
      message: { role: "user", content: job.prompt },
    });
    const project = path.join(job.cwd, "storefront");
    const log = path.join(fs.existsSync(project) ? project : job.cwd, "log.md");
    const input = {
      command: `echo "- ${host}" >> log.md`,
      description: "Note the machine",
    };
    hook("PreToolUse", {
      tool_name: "Bash",
      tool_input: input,
      tool_use_id: "t1",
    });
    await sleep(1000 * Number(job.prompt.match(/\bwork (\d+)/)?.[1] ?? 1));
    if (over) return;
    fs.appendFileSync(log, `- ${host}, ${label ?? model}: ${job.prompt}\n`);
    hook("PostToolUse", {
      tool_name: "Bash",
      tool_input: input,
      tool_use_id: "t1",
      tool_response: {},
    });
    const text = [
      `I run on **${host}**, on ${LABELS[job.model] ?? model} at ${job.effort} effort.`,
      before.length
        ? `Asked before: ${before.map((p) => `“${p}”`).join(", ")}.`
        : "A new conversation.",
      `\`log.md\` has ${fs.readFileSync(log, "utf8").trim().split("\n").length} line(s) here.`,
    ].join(" ");
    write({
      type: "assistant",
      sessionId: id,
      message: { role: "assistant", content: text },
    });
    keep({ state: "done" });
    hook("Stop", { last_assistant_message: text });
    status();
  }
  setInterval(() => {}, 1 << 30);
}

async function stop(short) {
  const job = read(jobFile(short)) ?? fail(`No job ${short}`);
  const pid = runs(job.id);
  if (!pid) return;
  process.kill(pid, "SIGTERM");
  for (let n = 0; n < 100 && alive(pid); n++) await sleep(50);
  console.log(`stopped ${short}`);
}

function remove(short) {
  const job = read(jobFile(short)) ?? fail(`No job ${short}`);
  if (runs(job.id)) fail(`${short} is running: stop it first`);
  fs.rmSync(path.dirname(jobFile(short)), { recursive: true });
  console.log(`removed ${short}`);
}

function agents() {
  const jobs = list("jobs")
    .map((dir) => read(path.join(dir, "state.json")))
    .filter(Boolean)
    .map((job) => ({
      sessionId: job.id,
      id: job.short,
      pid: runs(job.id),
      cwd: job.cwd,
      kind: "background",
      name: job.name,
      status: job.state === "working" ? "busy" : "idle",
      state: job.state,
      startedAt: job.startedAt,
    }));
  console.log(JSON.stringify(jobs));
}

/** The answer to the Agent SDK's `initialize`: the models there are. */
function models() {
  const models = Object.keys(FULL).map((value) => ({
    value,
    resolvedModel: FULL[value],
    displayName: LABELS[value],
    description: "",
    supportsEffort: true,
    supportedEffortLevels: ["low", "medium", "high"],
  }));
  console.log(
    JSON.stringify({
      type: "control_response",
      response: {
        subtype: "success",
        request_id: "models",
        response: { commands: [], models },
      },
    }),
  );
}

const [command, ...rest] = process.argv.slice(2);
if (command === "--bg") background([command, ...rest]);
else if (command === "run") await run(rest[0]);
else if (command === "stop") await stop(rest[0]);
else if (command === "rm") remove(rest[0]);
else if (command === "agents") agents();
else if (command === "-p") models();
else fail(`the rig's claude does not know ${command}`);
