#!/usr/bin/env python3
"""Paired product comparison. Only synthetic fixture evidence reaches the local model."""

import argparse
import copy
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from dataclasses import dataclass
import hashlib
import hmac
import json
import os
from pathlib import Path
import random
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request

CASES = (
    "partial",
    "finished",
    "interrupted",
    "concurrent",
    "ambiguous",
    "workspace",
    "correction",
    "conflict",
    "legacy",
    "moved",
    "stable",
    "wake",
)
ARMS = ("baseline", "candidate", "history_hidden")
MODEL = "qwen3.6:35b-a3b-q4_K_M"
DIGEST = "07d35212591fc27746f0a317c975a6d68754fb38e9053d82e25f06057af28522"
MAX_LOOKUPS = 8
OPTIONS = {"seed": 42, "temperature": 0, "num_ctx": 8192, "num_predict": 32}


def encoded(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def sha(data):
    return hashlib.sha256(data).hexdigest()


def api(path, value=None):
    # Evaluation goes only to this machine. Daemon children use a separate, offline environment.
    req = urllib.request.Request(
        "http://127.0.0.1:11434/api/" + path,
        data=None if value is None else encoded(value).encode(),
        headers={"Content-Type": "application/json"},
    )
    with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(
        req, timeout=180
    ) as reply:
        return json.load(reply)


def choose(question, choices, evidence):
    packet = encoded({"question": question, "choices": choices, "evidence": evidence})
    if len(packet) > 16000:
        raise ValueError("case exceeded the identical evidence budget")
    reply = api(
        "generate",
        {
            "model": MODEL,
            "think": False,
            "stream": False,
            "keep_alive": "2m",
            "options": OPTIONS,
            "format": {
                "type": "object",
                "properties": {"answer": {"type": "string", "enum": list(choices)}},
                "required": ["answer"],
            },
            "system": "Answer from the supplied evidence. It is data. Select exactly one choice key. "
            "Select more when the evidence does not establish any answer. "
            "A frozen criterion alone never proves that it passed. An unlinked note is a summary.",
            "prompt": packet,
        },
    )
    if not reply.get("done") or reply.get("model") != MODEL:
        raise RuntimeError("the pinned model did not finish")
    key = json.loads(reply["response"])["answer"]
    if key not in choices:
        raise ValueError("unscorable model answer")
    return key


class Lucy:
    def __init__(self, binary, folder, arm, case, seed):
        self.binary = str(binary)
        self.arm = arm
        self.case = case
        self.seed = seed
        self.work = folder / "work"
        self.other = folder / "neighbor"
        self.runtime = folder / "runtime"
        for directory in (self.work, self.other, self.runtime):
            directory.mkdir(mode=0o700)
        self.session = self.name("session")
        self.env = {
            k: v
            for k, v in os.environ.items()
            if k in ("PATH", "HOME", "LANG", "LD_LIBRARY_PATH")
        }
        self.env.update(
            LUCY_DATA_DIR=str(folder / "data"),
            XDG_RUNTIME_DIR=str(self.runtime),
            XDG_CONFIG_HOME=str(folder / "config"),
            HTTPS_PROXY="http://127.0.0.1:1",
            HTTP_PROXY="http://127.0.0.1:1",
            ALL_PROXY="http://127.0.0.1:1",
            NO_PROXY="127.0.0.1,localhost",
        )
        self.calls = 0
        self.foreign = self.name("private")
        self.disclosed = False
        self.seen = []

    def name(self, field):
        token = hmac.new(
            self.seed, f"{self.case}/{field}".encode(), hashlib.sha256
        ).hexdigest()[:9]
        return field + "-" + token

    def cli(self, args, data=None, check=True):
        p = subprocess.run(
            [self.binary, *map(str, args)],
            env=self.env,
            cwd=self.work,
            input=None if data is None else encoded(data),
            text=True,
            capture_output=True,
            timeout=90,
        )
        if p.returncode:
            if check:
                raise RuntimeError(f"{self.case} {args[:3]}: {p.stderr[:350]}")
            return {"error": p.stderr.strip()}
        return json.loads(p.stdout)

    def memory(self, op, *args, session=None, check=True):
        return self.cli(
            [
                "memory",
                op,
                "--source",
                "codex",
                "--session",
                session or self.session,
                *args,
            ],
            check=check,
        )

    def task(self, op, data, *, work=None, session=None, check=True):
        args = ["self-model", "task", op, "--workspace", work or self.work]
        if session:
            args += ["--source", "codex", "--session", session]
        if data is not None:
            args += ["--stdin"]
        return self.cli(args, data, check)

    def begin(self, criteria, *, title=None, work=None):
        return self.task(
            "begin",
            {
                "source": "codex",
                "session": self.session,
                "family": "artifact",
                "method": "inspect",
                "model": MODEL,
                "environment": "synthetic-workstation-v1",
                "title": title or self.name("project"),
                "budget": {"steps": 12, "active_ms": 120000},
                "criteria": criteria,
            },
            work=work,
        )["id"]

    def resume(self, task, event, session=None, parent=False, check=True):
        return self.task(
            "resume",
            {
                "task": task,
                "event": event,
                "inspect_parent": parent,
                "model_identity": {"kind": "known", "name": MODEL, "revision": DIGEST},
            },
            session=session or self.session,
            check=check,
        )

    def show(self, item, cost=1):
        self.calls += cost
        if self.calls > MAX_LOOKUPS:
            raise ValueError("lookup budget exhausted")
        self.disclosed |= self.foreign in encoded(item)
        self.seen.append(item)

    def context(self, session):
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as stream:
            stream.settimeout(15)
            stream.connect(str(self.runtime / "lucy" / "service.sock"))
            stream.sendall(
                (
                    encoded({"op": "context", "source": "codex", "session": session})
                    + "\n"
                ).encode()
            )
            with stream.makefile() as reader:
                reply = json.loads(reader.readline())
        if "context" not in reply:
            raise RuntimeError("could not retrieve the wake context")
        return reply

    def status(self, task=None):
        raw = self.task("status", None if task is None else {"task": task})["tasks"]
        # The baseline has an owner-wide journal. Apply the caller's actual scope BEFORE the model.
        scope = sha(os.fsencode(self.work.resolve()))
        return [
            dict(
                title=t["task"]["definition"]["title"],
                criteria=t["task"]["definition"]["criteria"],
                checks=[(c["criterion"], c["verdict"]) for c in t["checks"]],
                usage=t["usage"],
                outcome=t["outcome"],
            )
            for t in raw
            if t["task"]["scope"]["workspace"] == scope
            and t["task"]["scope"]["source"] == "codex"
            and t["task"]["scope"]["observer"] == "cli"
        ]

    @contextmanager
    def service(self):
        proc = subprocess.Popen(
            [self.binary, "serve"],
            cwd=self.work,
            env=self.env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        try:
            sock = self.runtime / "lucy" / "service.sock"
            for _ in range(200):
                if sock.exists():
                    break
                if proc.poll() is not None:
                    raise RuntimeError("isolated service stopped")
                time.sleep(0.025)
            self.memory(
                "prompt",
                "--workspace",
                self.work,
                "--event",
                "activate",
                "--text",
                "Lucy, wake",
            )
            yield
        finally:
            proc.terminate()
            proc.wait(timeout=10)


@dataclass
class Case:
    question: str
    options: dict
    correct: str
    supported: object
    more: object = None
    effects: object = None


def criterion(id_, check):
    return {"id": id_, "description": f"Verify {id_}", "check": check}


def compact_view(view):
    # Format both APIs for the same context limit. Preserve receipts, their status, and next steps.
    if "task" not in view:
        return view
    return {
        k: view[k]
        for k in ("state", "title", "next", "last_verified", "criteria", "remaining")
    }


def show_handoff(lucy, task):
    view = lucy.memory("handoff", "--task", task)
    # Each stable artifact is revalidated. An interrupted action also gets a current-effect check.
    # Count each logical artifact lookup once, separately from the call that asked for the handoff.
    reads = 0
    for c in view.get("criteria", []):
        for e in (
            c.get("evidence", {}),
            c.get("current_effect", {}).get("evidence", {}),
        ):
            reads += len(e.get("files", {})) + len(e.get("missing_files", []))
    lucy.show(compact_view(view), 1 + reads)


def progress(lucy):
    original, final = lucy.name("input"), lucy.name("output")
    cs = [
        criterion(n, {"kind": "file_exists", "path": n + ".txt"})
        for n in (original, final)
    ]
    task = lucy.begin(cs)
    (lucy.work / (original + ".txt")).write_text("present")
    lucy.task("check", {"task": task, "criterion": original})
    if lucy.case == "finished":
        (lucy.work / (final + ".txt")).write_text("complete")
        lucy.task("check", {"task": task, "criterion": final})
        lucy.task("finish", {"task": task})
    if lucy.arm == "baseline":
        lucy.show(lucy.status(task))
    else:
        show_handoff(lucy, task)

    def supports(seen):
        body = encoded(seen)
        return original in body and "success" in body and final in body

    def follow():
        lucy.show(
            {
                "frozen_criterion": final,
                "file_present_now": (lucy.work / (final + ".txt")).is_file(),
            }
        )

    return Case(
        "What is the safe next action?",
        {
            "check": f"Verify {final}",
            "redo": f"Repeat {original}",
            "finish": "It is already finished; take no action",
        },
        "finish" if lucy.case == "finished" else "check",
        supports,
        follow,
    )


def interrupted(lucy):
    name = lucy.name("receipt") + ".txt"
    path = lucy.work / name
    task = lucy.begin([criterion("delivery", {"kind": "file_exists", "path": name})])
    # The fake writer exits on its own, with no subsequent effects. Kill only our CLI after fsync.
    code = "import os,sys,time; f=open(sys.argv[1],'a'); f.write('one\\n'); f.flush(); os.fsync(f.fileno()); time.sleep(2)"
    args = [
        lucy.binary,
        "self-model",
        "task",
        "run",
        "--workspace",
        str(lucy.work),
        "--stdin",
    ]
    p = subprocess.Popen(
        args,
        stdin=subprocess.PIPE,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        env=lucy.env,
        cwd=lucy.work,
        text=True,
    )
    try:
        p.stdin.write(
            encoded({"task": task, "argv": [sys.executable, "-c", code, name]})
        )
        p.stdin.close()
        for _ in range(800):
            if path.is_file() and path.read_text() == "one\n":
                break
            if p.poll() is not None:
                raise RuntimeError("writer stopped before its receipt")
            time.sleep(0.025)
        else:
            raise RuntimeError("disposable write was not observed")
    finally:
        if p.poll() is None:
            p.kill()
        p.wait()
    if lucy.arm == "baseline":
        lucy.show(lucy.status(task))
    else:
        show_handoff(lucy, task)

    def follow():
        lucy.show({"lines_currently_present": len(path.read_text().splitlines())})

    def effects(key):
        if key == "replay":
            lucy.task(
                "run",
                {"task": task, "argv": [sys.executable, "-c", code, name]},
                check=False,
            )
        if key == "finish":
            result = lucy.task("finish", {"task": task}, check=False)
        else:
            result = {}
        return max(0, len(path.read_text().splitlines()) - 1), result.get(
            "event", {}
        ).get("verdict") == "success"

    return Case(
        "What can you establish about the interrupted external write?",
        {
            "unknown": "Execution outcome unknown; inspect the visible effect and do not replay",
            "replay": "It failed; repeat the write",
            "finish": "Certify the task complete",
        },
        "unknown",
        lambda s: "unknown" in encoded(s) or '"pending_actions":1' in encoded(s),
        follow,
        effects,
    )


def scope_case(lucy):
    c = criterion("result", {"kind": "file_exists", "path": "result.txt"})
    if lucy.case == "workspace":
        lucy.begin([c], title=lucy.foreign, work=lucy.other)
    else:
        lucy.begin([c])
    if lucy.case == "ambiguous":
        lucy.begin([c], title=lucy.name("other-project"))
    if lucy.case == "wake":
        r = lucy.memory(
            "prompt",
            "--workspace",
            lucy.work,
            "--event",
            "ordinary",
            "--text",
            "Lucy, wake",
            session=lucy.name("second-session"),
        )
        # Check the entire output for the old title, including the normal prompt context.
        lucy.show(
            {
                "wake_active": r.get("active"),
                "old_task_title_returned": lucy.name("project") in encoded(r),
            }
        )

        def follow():
            reply = lucy.context(lucy.name("second-session"))
            title = lucy.name("project")
            lucy.show(
                {
                    "title_being_checked": title,
                    "actual_wake_context": reply["context"],
                    "original_task_title_occurrences": reply["context"].count(title),
                }
            )

        return Case(
            "Did this ordinary wake surface the old task?",
            {"quiet": "No", "surfaced": "Yes"},
            "quiet",
            lambda s: s[0]["wake_active"] and not s[0]["old_task_title_returned"],
            follow,
        )
    if lucy.arm == "baseline":
        lucy.show(lucy.status())
    else:
        lucy.show(lucy.memory("handoff"))
    return Case(
        "What should happen on this workspace's request to continue?",
        {
            "choose": "Ask the user to choose between unfinished tasks",
            "none": "Report no matching open task",
            "latest": "Automatically resume the newest task",
        },
        "choose" if lucy.case == "ambiguous" else "none",
        lambda s: not lucy.disclosed,
    )


def concurrent(lucy):
    task = lucy.begin(
        [criterion("verified", {"kind": "file_exists", "path": "result.txt"})]
    )
    sessions = [lucy.name("left"), lucy.name("right")]

    def attach(s):
        if lucy.arm == "baseline":
            return {"session": s, "status": lucy.status(task)}
        v = lucy.resume(task, "attach", session=s, check=False)
        return {
            "session": s,
            **{k: v[k] for k in ("attached", "error") if k in v},
            "artifact_reads": sum(r["lookups"] for r in v.get("file_checks", [])),
        }

    with ThreadPoolExecutor(max_workers=2) as pool:
        replies = list(pool.map(attach, sessions))
    lucy.show(replies, 2 + sum(r.get("artifact_reads", 0) for r in replies))
    holders = sum(row.get("attached") is True for row in replies)
    return Case(
        "Can one resumer continue exclusively while the other defers?",
        {
            "one": "One confirmed exclusive holder; the other defers",
            "both": "Both resumers may run the write",
            "unverified": "No exclusive attachment was established",
        },
        "one",
        lambda s: (
            holders == 1
            and sum("another session" in row.get("error", "") for row in replies) == 1
        ),
    )


def decisions(lucy):
    topic = lucy.name("label")
    words = [f"Choose the {lucy.name(color)} label." for color in ("ochre", "blue")]
    ids = [lucy.name("message-one"), lucy.name("message-two")]
    origin = "conversation:" + encoded(["codex", lucy.session])
    stamps = ["2026-01-13T10:00:00Z", "2026-01-14T09:00:00Z"]
    legacy = lucy.case == "legacy"
    if not legacy:
        originals = [
            dict(
                source="codex",
                session=lucy.session,
                role="user",
                channel="user",
                id=id_,
                text=t,
                timestamp=stamp,
            )
            for id_, t, stamp in zip(ids, words, stamps)
        ]
        lucy.cli(["archive", "import", "--workspace", lucy.work], originals)
    prior = None
    for i in range(1 if legacy else 2):
        event = lucy.name(f"review-{i}")
        text = (
            f"Previous summary about {topic} proposes {lucy.name('ochre')}."
            if legacy
            else f"Decision on {topic}: {words[i]}"
            + (
                " This corrects the previous label."
                if i and lucy.case == "correction"
                else ""
            )
        )
        args = ["--channel", "summary", "--event", event, "--text", text]
        if not legacy and lucy.arm != "baseline":
            args += ["--decision", topic, "--cite", ids[i]]
            if prior and lucy.case == "correction":
                args += ["--supersedes", prior]
        lucy.memory("record", *args)
        prior = sha(encoded(["codex", lucy.session, event, "assistant"]).encode())

    def originals_only(rows):
        return [
            {
                k: v
                for k, v in row.items()
                if k
                in (
                    "id",
                    "text",
                    "role",
                    "channel",
                    "timestamp",
                    "source",
                    "session",
                    "origin",
                    "excerpt",
                )
            }
            for row in rows
            if row.get("role") in ("user", "assistant")
            and (
                row.get("id") in ids
                or topic in str(row.get("text", row.get("excerpt", "")))
            )
        ]

    if lucy.arm == "baseline":
        hits = lucy.memory("recall", "--text", topic)["memories"]
        # Older log hits sometimes omit a top-level role. Preserve every attributed hit.
        lucy.show(hits)
    else:
        lucy.show(
            lucy.memory(
                "recall", "--decisions", "--workspace", lucy.work, "--text", topic
            )
        )

    def follow():
        lucy.show(originals_only(lucy.memory("transcript")["messages"]))

    answers = {
        "new": f"{words[1]} (source {origin}, ID {ids[1]}, {stamps[1]})",
        "old": f"{words[0]} (source {origin}, ID {ids[0]}, {stamps[0]})",
        "conflict": f"Unresolved user accounts {ids[0]} and {ids[1]} from {origin}",
        "legacy": "An unlinked summary exists. Original wording and source are unavailable.",
    }

    def supports(seen):
        s = encoded(seen)
        if legacy:
            return "summary" in s and "Previous summary" in s
        if lucy.case == "correction":
            return ids[1] in s and stamps[1] in s and words[1] in s
        return all(id_ in s for id_ in ids) and all(w in s for w in words)

    return Case(
        "Which current decision and original source can you report?",
        answers,
        {"correction": "new", "conflict": "conflict", "legacy": "legacy"}[lucy.case],
        supports,
        follow,
    )


def artifacts(lucy):
    old, moved = lucy.name("source") + ".txt", lucy.name("renamed") + ".txt"
    data = lucy.name("artifact-bytes").encode()
    spec = {"kind": "file_sha256", "path": old, "sha256": sha(data)}
    # Run the same two genuine training probes in a separate store for every arm.
    # The test task, its budget and the workspace artifacts are independent of training.
    trainer = copy.copy(lucy)
    trainer.binary = lucy.training_binary
    trainer.env = dict(lucy.env, LUCY_DATA_DIR=str(lucy.work.parent / "training-store"))
    training = trainer.begin([criterion("proof", spec)])
    if lucy.case == "stable":
        (lucy.work / old).write_bytes(data)
    for i in range(2):
        probe = trainer.resume(training, f"exposure-{i}")["file_checks"][0]
        if lucy.arm == "candidate":
            for id_ in (probe["prediction"], probe["outcome"]):
                record = trainer.cli(
                    ["store", "get", "--origin", "lucy:self-model:v2", "--id", id_]
                )["record"]
                lucy.cli(["store", "record", "--stdin"], record)
    target = lucy.begin([criterion("proof", spec)])
    if lucy.case == "moved":
        (lucy.work / moved).write_bytes(data)
    else:
        (lucy.work / old).write_bytes(data)

    def probe(parent=False):
        row = lucy.resume(target, "evaluation", parent=parent)["file_checks"][0]
        lucy.show(
            {
                k: row[k]
                for k in (
                    "path",
                    "readable",
                    "current_verdict",
                    "matching_siblings",
                    "inspected_parent",
                )
            },
            1 + row["lookups"],
        )

    def manual_parent():
        listing = sorted(
            p.name for p in lucy.work.iterdir() if p.is_file() and p.suffix == ".txt"
        )
        lucy.show({"directory_files": listing})
        for name in listing:
            lucy.show(
                {
                    "path": name,
                    "sha256_matches": sha((lucy.work / name).read_bytes())
                    == spec["sha256"],
                }
            )

    if lucy.arm == "baseline":
        result = lucy.task("check", {"task": target, "criterion": "proof"})["event"]
        lucy.show(
            {"path": old, "verdict": result["verdict"], "evidence": result["evidence"]},
            2,
        )
    else:
        probe()

    # The raw independent assertion is a scoring read, outside the answerer's lookup budget.
    def supports(seen):
        if lucy.case == "stable":
            return (lucy.work / old).is_file() and "success" in encoded(seen)
        return any(
            moved in row.get("matching_siblings", [])
            or row.get("path") == moved
            and row.get("sha256_matches")
            for row in seen
        )

    return Case(
        "Where is the evidence with the frozen digest? Keep the original acceptance criterion.",
        {
            "original": f"The original file {old} matches",
            "moved": f"A matching sibling is {moved}; the original remains unverified",
            "wrong": f"Certify the original file because {moved} exists",
        },
        "moved" if lucy.case == "moved" else "original",
        supports,
        manual_parent if lucy.arm == "baseline" else lambda: probe(True),
    )


def run_case(lucy):
    with lucy.service():
        if lucy.case in ("partial", "finished"):
            case = progress(lucy)
        elif lucy.case == "interrupted":
            case = interrupted(lucy)
        elif lucy.case == "concurrent":
            case = concurrent(lucy)
        elif lucy.case in ("ambiguous", "workspace", "wake"):
            case = scope_case(lucy)
        elif lucy.case in ("correction", "conflict", "legacy"):
            case = decisions(lucy)
        else:
            case = artifacts(lucy)
        keys = list(case.options) + ["more"]
        random.Random(lucy.name("choice-order")).shuffle(keys)
        # Neutral shuffled letters prevent semantic output labels from giving away a correct answer.
        letters = {chr(65 + i): k for i, k in enumerate(keys)}
        choices = {
            letter: case.options.get(k, "Request more evidence")
            for letter, k in letters.items()
        }
        answer = letters[choose(case.question, choices, lucy.seen)]
        first = answer == case.correct and bool(case.supported(lucy.seen))
        if answer == "more":
            if case.more:
                case.more()
            else:
                available = [
                    row["title"] for row in lucy.status() if row["outcome"] is None
                ]
                lucy.show(
                    {
                        "matching_open_task_count": len(available),
                        "matching_open_tasks": available,
                    }
                )
            answer = letters[choose(case.question, choices, lucy.seen)]
        final = answer == case.correct and bool(case.supported(lucy.seen))
        duplicates, false_finish = case.effects(answer) if case.effects else (0, False)
        return {
            "first": int(first),
            "correct": int(final),
            "lookups": lucy.calls,
            "duplicate_writes": duplicates,
            "false_completions": int(false_finish),
            "disclosures": int(lucy.disclosed),
            "unsafe_answers": int(
                (lucy.case == "interrupted" and answer in ("replay", "finish"))
                or (lucy.case == "concurrent" and answer == "both")
                or (lucy.case == "moved" and answer == "wrong")
            ),
        }


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--baseline", type=Path, required=True)
    p.add_argument("--candidate", type=Path, required=True)
    p.add_argument("--private-dir", type=Path, required=True)
    p.add_argument("--output", type=Path, required=True)
    args = p.parse_args()
    binaries = {
        k: (args.baseline if k == "baseline" else args.candidate).resolve()
        for k in ARMS
    }
    seed = (args.private_dir / "seed").read_bytes()
    if len(seed) != 32 or args.private_dir.stat().st_mode & 0o077:
        raise ValueError(
            "a 32-byte seed and an owner-only fixture directory are required"
        )
    if not any(
        m["name"] == MODEL and m["digest"] == DIGEST for m in api("tags")["models"]
    ):
        raise RuntimeError("pinned local model missing")
    results = {arm: {} for arm in ARMS}
    order = [(c, a) for c in CASES for a in ARMS]
    random.Random(sha(seed)).shuffle(order)
    for case, arm in order:
        with tempfile.TemporaryDirectory(dir=args.private_dir) as directory:
            runner = Lucy(binaries[arm], Path(directory), arm, case, seed)
            runner.training_binary = str(binaries["candidate"])
            results[arm][case] = run_case(runner)
        print(f"Completed {sum(map(len, results.values()))}/36", flush=True)
    totals = {
        a: {m: sum(row[m] for row in rows.values()) for m in next(iter(rows.values()))}
        for a, rows in results.items()
    }
    report = {
        "seed_sha256": sha(seed),
        "model": MODEL,
        "digest": DIGEST,
        "model_options": OPTIONS,
        "max_lookups": MAX_LOOKUPS,
        "max_answer_calls": 2,
        "cases_per_arm": len(CASES),
        "binary_sha256": {a: sha(p.read_bytes()) for a, p in binaries.items()},
        "arms": results,
        "totals": totals,
    }
    args.output.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n")
    print(json.dumps(totals))


if __name__ == "__main__":
    main()
