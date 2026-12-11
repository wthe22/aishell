# Editor support for Balm

Syntax highlighting for `*.balm` files, and for ```` ```balm ```` code blocks in Markdown.

| Folder              | What                                                                        |
|---------------------|-----------------------------------------------------------------------------|
| `tree-sitter-balm/` | The grammar: a [tree-sitter](https://tree-sitter.github.io) parser for Balm |
| `zed/`              | The extension for the [Zed](https://zed.dev) editor, built on that grammar  |

![Balm code with syntax highlighting](preview.png)

(Rendered by tree-sitter's own highlighter from the same rules, with the colors of Zed's One Dark
theme; your theme decides the actual colors.)

## Zed

You need `git` and Rust installed with rustup (Zed compiles the grammar to WebAssembly itself and
downloads the compiler it needs on first use, which takes a minute).

1. Prepare the extension for this machine:

   ```sh
   balm editors/zed/setup.balm
   ```

   Zed only loads a grammar from a git repository at one exact commit. The script therefore keeps
   a small git repository with a copy of the grammar in `editors/zed/grammar-repo`, commits what
   changed, and writes `editors/zed/extension.toml` pointing at it. Both are specific to your
   machine and ignored by the project's own git. Nothing is pushed.

2. In Zed, open the command palette (`Ctrl+Shift+P`), run **zed: install dev extension** and
   choose the `editors/zed` folder.

Open any `.balm` file: the language shows as **Balm** in the status bar. If it does not, run
**zed: open log** and look for lines mentioning `balm`.

What you get:

- highlighting of keywords, strings, `{interpolation}` inside strings and commands, numbers,
  comments, function and method calls, record keys, and `$` commands (program name, `--flags`,
  pipes and redirections);
- the same highlighting inside ```` ```balm ```` blocks of Markdown files, so the files in `docs/`
  read well in Zed;
- bracket matching and auto-closing, indentation after `{ [ (`, comment toggling (`Ctrl+/`), an
  outline of functions, and Vim text objects for functions and comments.

Zed puts its build output in `editors/zed/grammars/`; that folder can be deleted at any time
(and so can `editors/zed/grammar-repo`: the script recreates it).

Installed this way and seen working in Zed 1.32.0 on Windows 11 (December 2026).

## Other editors

`tree-sitter-balm` is a standard tree-sitter grammar with `queries/highlights.scm`, which is what
Neovim (nvim-treesitter), Helix and Emacs (treesit) consume; none of those has been set up or
tried here. VS Code needs a TextMate grammar instead, which does not exist yet.

## Changing the grammar

The grammar mirrors `src/lexer.rs` and `src/parser.rs` of the interpreter; when the language's
syntax changes, the grammar has to follow. With the tree-sitter CLI (`npm install tree-sitter-cli`
or `cargo install tree-sitter-cli`; it needs a C compiler):

```sh
cd editors/tree-sitter-balm
tree-sitter generate --abi 14     # grammar.js -> src/parser.c
tree-sitter test                  # test/corpus (parse trees) and test/highlight (colors)
tree-sitter parse ../../examples/*.balm --quiet   # prints only files with syntax errors
balm ../zed/setup.balm            # commit, update the extension; then Rebuild in Zed
```

- `grammar.js` is the grammar; `src/scanner.c` decides the two things a grammar rule cannot:
  which line breaks end a statement, and which pieces of a command belong to the same word.
- `queries/highlights.scm` assigns colors (capture names) to syntax nodes. `setup.balm` copies it
  to `zed/languages/balm/`, so edit it here, not there. The other `*.scm` files in
  `zed/languages/balm/` (brackets, indents, outline, overrides, textobjects) are specific to Zed.
- `tree-sitter test --update` rewrites the expected trees in `test/corpus` from the current
  parser: read the diff before trusting it.

Checked when this was written (tree-sitter CLI 0.27.2): every `.balm` file under `examples/`,
`tests/scripts/`, `tests/helpers/` and `scripts/`, and every ```` ```balm ```` block in `README.md`,
`CLAUDE.md` and `docs/*.md`, parses without a syntax error (296 pieces of code; the 4 exceptions
are `{ ... }` placeholders in `docs/builtins.md`, which the interpreter rejects as well).
