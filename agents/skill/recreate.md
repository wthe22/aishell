# Re-creating a script in Balm

Use this when the user says something like "read `tools/cleanup.py` and try to re-create it
with Balm". The point is to evaluate Balm on a real script: does the Balm version behave the
same, how hard was it to write, what was missing. The Balm version is a trial piece. It does not
replace the original, and nothing in the project changes, unless the user says so.

The work has four parts, in this order. Do not skip ahead to running things.

## 1. Read the original. Do not run it.

Read all of it, and write down for yourself:

- **what it takes in:** arguments and options, environment variables, the files and directories
  it reads, the programs it asks for information;
- **what it changes:** every file or directory it creates, overwrites, moves or deletes, and
  every program it runs that changes something (a commit, a push, an upload, an install);
- **what it gives back:** what it prints, and its exit codes;
- **how it protects itself:** a dry-run or list-only option, a confirmation question, a refusal
  to run in the wrong place, a limit on what it will touch.

The second item is the list you test against. If you cannot tell from the code what a step
changes, ask the user instead of finding out by running it.

## 2. Write the Balm version

- Read `balm cheatsheet` first if you have not in this session. Do not guess syntax.
- Put it in `~/.balm/recreated/<project>/<name>.balm` (under `$BALM_HOME` if that is set; make
  the folder if it is not there). `<project>` is the name of the repository, or of the top
  folder of the collection the script is in. That is outside every repository, and it is where
  the person evaluating Balm looks. If the user names another place, use that instead.
- Keep the behavior: the same arguments and options (`parse_args`), the same output, the same
  exit codes (`exit(n)`), the same defaults, and every protection from the list above. This is
  a re-creation, not a redesign. An idea for improving the script goes in your answer, not in
  the code.
- A variant the user asks for (a second mode, a wider scope) becomes an option of the same
  script if the original would naturally have had it as one, or a second file next to the
  first: `<name>-<variant>.balm`. Give a variant that changes more than the original the same
  protections, and say in your answer what more it touches.
- If Balm cannot do a step, keep calling the program the original calls, or leave the step out
  and say so. Either way it is a `missing:` note.
- A question the original asks stays a question (`input()`, `confirm()`); in tests, answer it
  on stdin.
- The file is kept as a reference, so it starts with a header of at most 8 comment lines of at
  most 100 characters, filled in after testing. Facts only, no sentences; leave out a line that
  has nothing to say. "Attempts" counts the runs up to the first one that worked:

```balm
# Re-created from: cleanup.py (Python, 120 lines) -> 70 lines of Balm; 2026-12-13, balm 0.1.1
# By: <who wrote it: model or person> | attempts until it ran: 3
# Result: same behavior            (or: differs: prints paths with /)
# Tested: check ok | dry run 4 steps = original | real run on a copy = original's result
# Time: original 0.41 s, Balm 0.06 s (same copy, 40 files)
# Not tested: the upload step (reaches a server)
# Missing in Balm: no way to set a file's modification time
```

## 3. Test it: the safest check first

Each step must pass before the next one.

1. **Syntax.** `balm --check <file>` runs nothing.
2. **Dry run, in the place the script is meant for.** `balm --dry-run <file> <arguments>` reads
   as usual and changes nothing: it prints one `dry run:` line for each thing it would create,
   change, delete or start. Compare that list with what the original changes (part 1): the same
   things, the same number of them, nothing else. For a script that only reads, the list must
   be empty: that is the check.
   - Later steps see what earlier ones would have done with Balm's own functions (a file
     written, moved or deleted), so the list is complete without changes to the script. They do
     not see what a skipped program would have done.
   - A script that decides by the output of a command needs that output: put
     `--allow "git status"` (the first words of the command) before the script, only for
     commands that do nothing but read.
   - If the original has its own list-only mode, and reading its code shows that mode changes
     nothing, run it and compare the two lists item by item.
3. **A real run, only on data that may be changed.** That is one of two things:
   - data the user called disposable in this conversation (a dev data directory, "safe to
     remove"), or
   - a copy you make in your scratch directory: a few files of each kind the script treats
     differently, including some it must leave alone. A sample is enough; do not copy a large
     data folder whole.

   Never decide for yourself that something may be changed because it looks like test data.
   List the files before the run and after it: exactly what the dry run listed must have
   changed, and nothing else.
4. **Against the original, where that is safe.** Run the original on a second, identical copy
   and compare the two results: the files that are left, and what was printed. Note how long
   each took. Never run the original on anything but a copy or data the user called disposable,
   and not at all unless reading it showed that it changes nothing outside the directory you
   give it (no registry, no system settings, no network, no other folders). If the original
   asks questions, answer them on stdin. If it does not run at all, fix a copy of it with the
   smallest change that makes it run, compare against that, and name the change in the header.
   To time a script that deletes or moves things, time its list-only mode or the dry run.
5. **The cases off the main path:** no arguments, a wrong argument, an empty directory, a
   directory that does not exist, a second run after the first.
   - A script that works on its own folder, or on the current directory, when it gets no
     argument does the same in Balm, and the Balm version lives next to other re-created
     scripts. Try that case as a dry run only, or with a copy of the script in a scratch folder.

Some steps are never run for real in a test, in either version: anything that reaches a remote
(push, deploy, upload, send), installs something, or touches real data, accounts or
credentials. For those the dry-run list is the test. Say in your answer that they were not run.

Clean up the copies you made. If you changed disposable data the user pointed you to, say what
state it is in now, and restore it only if the user asked you to.

## 4. Report: to the user, and to Balm

Your answer to the user is short: the path of the Balm version, then one small table or at
most ten lines. No paragraphs; the header in the file carries the details.

- what you checked and what came out: syntax, dry-run list, real run and on what, comparison
  with the original, the other cases;
- **what you did not test, and why;**
- every difference in behavior from the original, including ones you think are improvements.

To Balm, the feedback this is done for: one note for each thing you noticed, with the usual
prefixes (`bug:`, `friction:`, `missing:`, `docs:`, `good:`), and one summary note:

```sh
balm feedback "recreated: [by <who>] Python, 120 lines -> 70 lines of Balm. Kind of script: finds generated files under a data directory by name pattern and deletes them, with a list-only option. Result: same behavior. Tested: check, dry run, real run on a copy, compared with the original on a second copy. Attempts until it ran: 3. Hardest part: ... Missing: ..."
```

Keep the notes general, as always: the kind of script, never the project's name, its paths or
its code.
