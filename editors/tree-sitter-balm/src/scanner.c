// The part of Balm's lexing that needs more lookahead than a grammar rule has.
// It mirrors `newline()` / `continues_on_next_line()` and `word()` in the interpreter's src/lexer.rs.

#include "tree_sitter/parser.h"

enum TokenType {
  NEWLINE,        // a line break that ends a statement
  CONCAT,         // zero width: the next piece belongs to the same command word
  ERROR_SENTINEL, // only valid while tree-sitter is recovering from a syntax error
};

void *tree_sitter_balm_external_scanner_create(void) { return NULL; }

void tree_sitter_balm_external_scanner_destroy(void *payload) { (void)payload; }

unsigned tree_sitter_balm_external_scanner_serialize(void *payload, char *buffer) {
  (void)payload;
  (void)buffer;
  return 0;
}

void tree_sitter_balm_external_scanner_deserialize(void *payload, const char *buffer, unsigned length) {
  (void)payload;
  (void)buffer;
  (void)length;
}

static bool is_name_start(int32_t c) {
  return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c == '_' || c >= 0x80;
}

static bool is_name_char(int32_t c) { return is_name_start(c) || (c >= '0' && c <= '9'); }

// Is the lexer at this keyword, followed by something that is not part of a name?
static bool at_keyword(TSLexer *lexer, const char *word) {
  for (; *word; word++) {
    if (lexer->lookahead != (int32_t)*word) return false;
    lexer->advance(lexer, false);
  }
  return !is_name_char(lexer->lookahead);
}

// Called at the first significant character after a line break: does that line continue the
// expression before the break?
static bool continues_statement(TSLexer *lexer) {
  int32_t first = lexer->lookahead;
  switch (first) {
    case '+':
    case '*':
    case '%':
    case '<':
    case '>':
      return true;
    case '.':
      lexer->advance(lexer, false);
      return is_name_start(lexer->lookahead); // .name, but not a `..` range
    case '?':
      lexer->advance(lexer, false);
      return lexer->lookahead == '.' || lexer->lookahead == '?';
    case '&':
    case '|':
      lexer->advance(lexer, false);
      return lexer->lookahead == first;
    case '=':
    case '!':
      lexer->advance(lexer, false);
      return lexer->lookahead == '=';
    // `else`, `catch` and `finally` may follow the closing brace on the next line
    case 'e':
      return at_keyword(lexer, "else");
    case 'c':
      return at_keyword(lexer, "catch");
    case 'f':
      return at_keyword(lexer, "finally");
    default:
      return false;
  }
}

bool tree_sitter_balm_external_scanner_scan(void *payload, TSLexer *lexer, const bool *valid_symbols) {
  (void)payload;
  if (valid_symbols[ERROR_SENTINEL]) return false;

  if (valid_symbols[CONCAT] && !lexer->eof(lexer)) {
    switch (lexer->lookahead) {
      case ' ':
      case '\t':
      case '\r':
      case '\n':
      case '|':
      case ';':
      case '<':
      case '>':
      case ')':
      case '}':
        break; // the word ends here
      default:
        lexer->result_symbol = CONCAT;
        return true;
    }
  }

  if (!valid_symbols[NEWLINE]) return false;

  while (lexer->lookahead == ' ' || lexer->lookahead == '\t' || lexer->lookahead == '\r') {
    lexer->advance(lexer, true);
  }
  if (lexer->lookahead != '\n') return false;
  lexer->advance(lexer, false);
  lexer->mark_end(lexer);

  // Blank lines belong to the same break; comment lines are looked through but not consumed.
  bool in_comment_lines = false;
  for (;;) {
    int32_t c = lexer->lookahead;
    if (c == ' ' || c == '\t' || c == '\r' || c == '\n') {
      lexer->advance(lexer, false);
      if (c == '\n' && !in_comment_lines) lexer->mark_end(lexer);
    } else if (c == '#') {
      in_comment_lines = true;
      while (lexer->lookahead != '\n' && !lexer->eof(lexer)) lexer->advance(lexer, false);
    } else {
      break;
    }
  }
  if (!lexer->eof(lexer) && continues_statement(lexer)) return false;

  lexer->result_symbol = NEWLINE;
  return true;
}
