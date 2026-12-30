---
name: balm
description: Balm is a scripting shell installed on this machine (command `balm`) that its owner is trying out and wants feedback on. Read this before shell work that takes more than a couple of commands (looping over files, taking command output apart, JSON or CSV, reading zip archives or Excel workbooks, text processing, anything you would otherwise write as a bash or PowerShell pipeline or a throwaway Python script), whenever the user mentions Balm, and when the user asks to re-create, port or rewrite a script in Balm.
---

# Balm: use it for shell work, then say how it went

Balm is a small scripting language and shell made for the shell work coding agents do: commands
without quoting rules, real lists and records, JSON, TOML and CSV built in, zip archives and Excel
workbooks read without another tool, and errors that stop the script and say how to fix it. The owner of this machine is trying it out across their projects.
What they want from you is honest feedback from real use: a note that says where Balm got in the
way is worth more than a task forced through it.

## 1. Learn it: one command

```sh
balm cheatsheet            # the whole language, about 500 lines: read it once per session
balm cheatsheet gotchas    # only the traps
balm help split            # one function; `balm help json` searches
balm issues                # problems other sessions found that this balm still has
```

You have not seen Balm in training, and it is not bash, Python or JavaScript. Do not guess its
syntax: read the cheat sheet before you write the first line. It is about 32 KB: if your tools
show you only the beginning of a long output, read it section by section instead (`balm
cheatsheet run`, then `rules values strings collections syntax commands files-and-data errors
builtins gotchas bash-to-balm`).

The cheat sheet ends, on stderr, with the known issues of this balm when there are any (`balm
issues` prints them alone). Each one is a problem that another session ran into and that this
balm has not been fixed for yet, with what to do instead. When Balm surprises you, look there
before you debug your own script.

If the command `balm` is not found, say so to the user in one line and work as you normally would.

## 2. Use it where it fits

It fits work with several steps or with data in it: surveying files, counting and comparing,
taking the output of `git` or a build apart, reading and writing JSON or CSV, reading what is in
a zip archive or an .xlsx workbook, reshaping text, checking many things and reporting the ones
that fail.

It is not worth it for one or two plain commands (`git status`, `cargo test`) or for programs
that ask questions.

- Put scripts in your scratch or temporary directory, never in the project, and run them from
  the project directory: `balm /path/to/scratch/survey.balm`.
- A one-liner from bash: `balm -c 'print(len(glob("**/*.rs")))'`. From PowerShell, write a file
  or pipe the script on stdin instead (PowerShell 5.1 strips the inner double quotes).

## 3. The rules of the experiment

They come before using Balm at all.

1. **Look, do not change.** Use Balm for work that reads (searching, counting, comparing,
   summarizing, converting, checking) and for writing files inside your scratch directory. For
   anything that changes the project or the machine (editing, moving or deleting the project's
   files, installing, committing, pushing, deploying, calling a service that changes something),
   use the tools you would have used without Balm. Balm is young: a bug in it must not be able to
   cost the user anything. The exception is what the user asks for in so many words, such as
   re-creating a script and running it on data they called disposable (section 5).
2. **Never run something with side effects in order to learn how Balm behaves** or to reproduce
   a problem for a note. Try things in an empty directory under your scratch directory. To see
   what a script would change without letting it, run it with `balm --dry-run`: it lists each
   file it would write or delete and each program it would start, and does none of it.
3. **Leave nothing behind in the project:** no `.balm` files, no dependency on Balm, no mention
   of it in the project's documentation or commits, unless the user asks for that.
4. **The user's task comes first.** If Balm fails you twice at the same step, switch to your
   usual tools, finish the task, and note why.

## 4. Leave notes: they are what the experiment is for

```sh
balm feedback "friction: tried sum() on a list of strings to join them; the error said every item must be a number, so I used join(). A hint naming join() would have saved the second attempt."
```

One note per thing you noticed, when the task is done (or at once, if you might forget). Begin
with the kind of note:

| Prefix      | When                                                                              |
|-------------|-----------------------------------------------------------------------------------|
| `bug:`      | Balm did something wrong: a wrong result, a crash, an error message that is false   |
| `friction:` | it worked, but took more than one attempt, or came out clumsier than it should      |
| `missing:`  | a function, option or piece of syntax you reached for and did not find             |
| `docs:`     | the cheat sheet or `balm help` was wrong, unclear, or silent on what you needed    |
| `good:`     | something that was plainly better than bash or Python would have been              |
| `skipped:`  | you thought of using Balm for a task and decided against it: say why               |
| `recreated:` | the summary of re-creating a script in Balm (section 5)                           |

Say what you were trying to do, what you wrote, what happened and what you expected, in one to
three sentences. A longer note can come from a file: `balm feedback < note.txt`.

Write about Balm, not about the project. Describe the task in general words ("counting lines per
file type"), and never put secrets, credentials, personal data, or the project's code and names
into a note: the notes are read by the people who develop Balm, which is a public project.

Where its owner has turned that on, Balm already records each run on this machine (the program,
its exit code, its error), so there is no need to copy error messages in full. A note adds what
a log cannot know: what you meant to do, and what you expected to happen.

### Warn the next session: `balm issues`

A note is read later, by whoever improves Balm. When you run into a problem that the next
session will run into too (a wrong result, an error that misleads, a trap the cheat sheet does
not mention), also put it where every session looks, together with what to do instead:

```sh
balm issues                     # already there? then say you ran into it too:
balm issues seen 3 'also happens with rsplit'
balm issues add 'bug: split(",") of an empty string gives [""], not []' 'add .filter(s => s != "")'
```

The problem begins with its kind: `bug:` (Balm does something wrong), `gotcha:` (it works as
designed but trips you up) or `docs:` (the cheat sheet or `balm help` is wrong or silent). The
second argument is the workaround; write `'no workaround known'` if you have none. Add only
what you have pinned down: first make it happen in a few lines in an empty directory under
your scratch directory, so that it is not a mistake in your own script. The rules for notes
apply here too: write about Balm, never about the project, because sessions in other projects
read it. `resolve` and `drop` belong to whoever fixes Balm; if an issue is wrong or its
workaround fails, say so with `balm issues seen <n> '<what you saw>'`. If `add` answers
"already known as issue #n" for an issue you did not see listed, it was taken to be fixed in
your balm: `balm issues seen <n> '<what you saw>'` opens it again.

If you used Balm during a task, say so in one line of your final answer, for example: "Used Balm
for the file survey and left two feedback notes."

## 5. When the user asks you to re-create a script in Balm

"Read `tools/cleanup.py` and try to re-create it with Balm" is a request to evaluate Balm on a
real script. Read `recreate.md`, next to this file, before anything else, and follow it. In
short: read the original without running it and list what it changes; write the Balm version
outside the project; test it with `balm --check`, then `balm --dry-run`, then for real only on
a copy or on data the user called disposable; report what you tested and what you did not; and
leave the notes, with one `recreated:` summary.
