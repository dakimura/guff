#!/usr/bin/env python3
"""Human decisions through GitHub issues, for the autopilot driver.

    human_issues.py ask    --repo O/R --file question.md      # open a needs-human issue (once per title)
    human_issues.py ingest --repo O/R --journal J --seen S    # owner's answers -> HUMAN-DECISION, close
    human_issues.py list   --repo O/R                         # open questions, as Markdown (for signals)

The question file is Markdown: the first `# ` line is the title, the rest the body.

Only comments by the repository owner are taken as answers. The repository is
public: anyone can comment, and an answer becomes an instruction to the next
worker, so a stranger's comment must never reach the journal. The driver posts
with the same account, so its own comments carry MARK and are skipped.

Runs only from the driver (run.sh), never from a worker session; guard.py refuses
`gh issue` writes in worker sessions so questions are not opened twice.
"""
import argparse
import datetime
import json
import os
import subprocess
import sys

LABEL = "needs-human"
PREFIX = "[autopilot] "
MARK = "<!-- guff-autopilot -->"


def gh(*args, stdin=None):
    r = subprocess.run(["gh", *args], input=stdin, capture_output=True, text=True, timeout=120)
    if r.returncode != 0:
        raise RuntimeError(f"gh {' '.join(args[:3])}: {r.stderr.strip()[:300]}")
    return r.stdout


def open_questions(repo):
    out = gh("issue", "list", "-R", repo, "--label", LABEL, "--state", "open",
             "--limit", "100", "--json", "number,title,url")
    return json.loads(out or "[]")


def scrub(text):
    # Local paths name the machine's user; the issue is public.
    home = os.path.expanduser("~")
    return text.replace(home, "~")


def ask(a):
    with open(a.file) as f:
        lines = f.read().strip().splitlines()
    if not lines:
        raise RuntimeError("empty question file")
    title = lines[0].lstrip("#").strip()[:120] or "autopilot needs a decision"
    body = "\n".join(lines[1:]).strip()
    full_title = PREFIX + title
    for q in open_questions(a.repo):
        if q["title"] == full_title:
            print(f"already open #{q['number']} {q['url']}")
            return 0
    # Idempotent: fails only because the label exists.
    subprocess.run(["gh", "label", "create", LABEL, "-R", a.repo, "--color", "D93F0B",
                    "--description", "autopilot is waiting for a human decision"],
                   capture_output=True, text=True, timeout=60)
    footer = (
        "\n\n---\n"
        "**How to answer**: comment on this issue with your decision. Only comments by the "
        "repository owner are taken. Within a few minutes the driver copies the answer into its "
        "journal as a `HUMAN-DECISION`, closes this issue, and follows the decision from the "
        "next iteration.\n"
        f"{MARK}"
    )
    url = gh("issue", "create", "-R", a.repo, "--title", full_title, "--label", LABEL,
             "--body-file", "-", stdin=scrub(body) + footer).strip()
    print(f"opened {url}")
    return 0


def ingest(a):
    owner = a.repo.split("/")[0].lower()
    try:
        with open(a.seen) as f:
            seen = set(f.read().split())
    except FileNotFoundError:
        seen = set()
    for q in open_questions(a.repo):
        n = q["number"]
        comments = json.loads(gh("api", "--paginate", f"repos/{a.repo}/issues/{n}/comments") or "[]")
        answers = [
            c for c in comments
            if str(c["id"]) not in seen
            and (c.get("user") or {}).get("login", "").lower() == owner
            and c.get("author_association") == "OWNER"
            and MARK not in (c.get("body") or "")
        ]
        if not answers:
            continue
        title = q["title"].removeprefix(PREFIX)
        text = "\n\n".join(c["body"].strip() for c in answers)
        today = datetime.date.today().isoformat()
        with open(a.journal, "a") as f:
            f.write(f"\n### HUMAN-DECISION {today} {title}（issue #{n}）\n{text}\n")
        # Record before closing: a failed close must not ingest the same answer twice.
        with open(a.seen, "a") as f:
            f.writelines(f"{c['id']}\n" for c in answers)
        gh("issue", "comment", str(n), "-R", a.repo, "--body",
           f"{MARK}\nRecorded in the journal as a `HUMAN-DECISION`. The next iteration will follow it.")
        gh("issue", "close", str(n), "-R", a.repo, "--reason", "completed")
        print(f"ingested #{n} {title}")
    return 0


def list_(a):
    for q in open_questions(a.repo):
        print(f"  - #{q['number']} {q['title'].removeprefix(PREFIX)}")
    return 0


def main():
    p = argparse.ArgumentParser()
    p.add_argument("cmd", choices=["ask", "ingest", "list"])
    p.add_argument("--repo", required=True)
    p.add_argument("--file")
    p.add_argument("--journal")
    p.add_argument("--seen")
    a = p.parse_args()
    try:
        return {"ask": ask, "ingest": ingest, "list": list_}[a.cmd](a)
    except Exception as e:  # the driver logs this and carries on
        print(f"human_issues {a.cmd}: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
