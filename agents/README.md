# Balm for coding agents: use it everywhere, collect what goes wrong

Balm was built for the shell work coding agents do. This folder is how you find out whether it
delivers: it makes the agent sessions in all your projects aware of Balm, tells them when to use
it and when not to, and has them leave feedback that you (or an agent working on Balm) can
evaluate later.

| File                | What it is                                                                    |
|---------------------|-------------------------------------------------------------------------------|
| `skill/SKILL.md`    | the instructions an agent loads before shell work: how to learn Balm, the rules of the experiment, how to leave notes |
| `skill/recreate.md` | what an agent follows when you ask it to re-create one of your scripts in Balm: write it, test it safely, report |
| `pointer.md`        | a few lines for your global instructions file, so that every session knows the skill exists |
| `../scripts/usage-report.balm` | turns the collected notes and logs into a report                   |

## What an agent is told

1. Learn Balm from `balm cheatsheet` instead of guessing.
2. Use it for shell work with several steps or with data in it, not for single commands.
3. **Look, do not change:** Balm is used for work that reads, and for files in the agent's own
   scratch directory. Anything that changes the project or the machine goes through the tools the
   agent would have used anyway. Nothing with side effects is ever run to try Balm out.
4. Leave nothing behind in the project.
5. Leave notes with `balm feedback "..."`, each starting with `bug:`, `friction:`, `missing:`,
   `docs:`, `good:` or `skipped:`, and containing nothing private.
6. Warn each other: read the known issues before writing Balm (`balm cheatsheet` ends with
   them, `balm issues` prints them alone), and when a problem would trip the next session up
   too, add it there with what to do instead (`balm issues add 'bug: ...'
   '...'`), or say `balm issues seen <n>` if it is listed already. An issue stays listed until
   a balm built after its fix is installed, so a fix that has landed in the source but not on
   the machine yet still comes with its workaround.
7. When asked to re-create a script in Balm: follow `recreate.md` (below).

### How far agents may go

Point 3 is the cautious setting, and the one in the file. It keeps a bug in Balm from costing
you anything, and it means the parts of Balm that change things (`rm`, `mv`, `edit`, running
programs that write) are exercised only when you ask for it. If you want that coverage from
everyday use, replace rule 1 in `skill/SKILL.md` with this one:

```text
1. **Dry run before anything that cannot be undone.** Use Balm wherever you would have used a
   shell or a throwaway script, also for steps that change the project, with the same care and
   the same permission you would need for that step with any other tool. Before a Balm script
   deletes, overwrites or moves anything outside your scratch directory, run it once with
   `balm --dry-run` and read the list: if the list is not exactly what you meant, fix the
   script; if the real run then changes anything that was not on the list, stop and leave a
   `bug:` note. Committing, pushing, deploying and installing stay with your usual tools.
```

A dry run shows what a script would change; it does not make a wrong script safe. What protects
you in either setting is that the agent reads the list before the real run, and your own
permission settings.

## Re-creating a script

In any project, say:

> read `tools/cleanup.py` and try to re-create it with Balm

The agent then follows `skill/recreate.md`: it reads the original without running it and lists
what it changes; writes the Balm version to `~/.balm/recreated/<project>/` (outside the
project); checks it with `balm --check`, then with `balm --dry-run` against the original's list
of changes, then for real only on a copy it made or on data you called disposable in your
message; and reports what it tested and what it did not. For Balm it leaves the usual notes plus
one that begins `recreated:`. If there is data it may use up, say so in the same message
("dev data, safe to remove: `var/dev-data`").

## Setting it up (Claude Code)

The paths are the ones Claude Code reads for every project: `~` is your home directory
(`C:\Users\<you>` on Windows).

1. **Put `balm` on your `PATH`.** From a checkout of this repository:

   ```sh
   cargo install --path . --locked      # copies balm into ~/.cargo/bin
   ```

   or unpack a release there. Agents then run this copy, not the one you are developing: run
   the command again when they should get a newer Balm.

2. **Install the skill:** copy the two files in `agents/skill/` to `~/.claude/skills/balm/`.

3. **Tell every session about it:** add the text of `agents/pointer.md` to `~/.claude/CLAUDE.md`
   (create the file if there is none).

4. **Turn on the run log, for agent sessions only:** in `~/.claude/settings.json`, add

   ```json
   { "env": { "BALM_LOG": "1" } }
   ```

   to what is there. Your own terminal is not affected; set `BALM_LOG=1` there too if you want
   your own runs in the log.

Start a new session in another project and ask it what Balm is: it should know, and
`balm feedback` there should print where the notes are kept, `balm issues` what is known.

Nothing in these steps gives an agent permission to do anything: whether a session may run
`balm` at all is decided by your permission settings, as for any other command.

## Evaluating

Everything lands in `~/.balm` (or `$BALM_HOME`): `feedback.jsonl` holds the notes,
`issues.jsonl` the known issues, `runs.jsonl` the log, `recreated/` the scripts that were
re-created. The report starts with the open issues: they are what other sessions are working
around right now. After a fix, close one with the binary that has it, from the checkout:
`target/release/balm.exe issues resolve <n> '<what changed>'` (or `drop <n> '<why>'` when it was
not Balm's problem); sessions stop seeing it once that build, or a later one, is installed. A
session that runs into it again with such a build says `balm issues seen <n>`, and it is open
again. From a checkout of this repository:

```sh
balm scripts/usage-report.balm           # what is new since the last --mark
balm scripts/usage-report.balm --full    # with every program that failed
balm scripts/usage-report.balm --mark    # when the findings have been dealt with
```

The report shows the notes, the runs per project, the errors grouped so that the same mistake
made with different names counts once, the help topics that were asked for and those that do not
exist, and the programs that were not found.

Reading the report is safe; running what is in it is not. A logged program was written for
another directory and another state of the machine, so never run one as it is: reproduce the
problem with a small example of your own in an empty directory, and if the logged program itself
must be looked at in motion, run it there with `BALM_DRY_RUN=1` and read the list.

## What is recorded, and where it goes

Nothing leaves the machine: Balm has no code that sends these files anywhere. A note or an issue
holds its text, the time, the Balm version and the directory it was left from; unlike notes,
issues are read by the sessions of all your projects. A log line holds the same,
plus what was run, its exit code, its errors and the text of the program (up to 6000 bytes).
A re-created script is kept whole. That is code and paths from your projects, so treat `~/.balm`
as private, and do not paste a report into an issue without reading it first.
`balm scripts/privacy-check.balm`, run in a checkout of this repository before a commit or a
push, looks for exactly that: paths, folder names and addresses of your machine and of the
projects in `~/.balm` in the files git would publish.

## Switching it off

Remove the `env` entry, the lines in `~/.claude/CLAUDE.md` and the folder
`~/.claude/skills/balm`. Delete `~/.balm` to discard what was collected.
