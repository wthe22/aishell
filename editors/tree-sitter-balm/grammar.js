/**
 * Tree-sitter grammar for Balm (https://tree-sitter.github.io), used for syntax highlighting in
 * editors such as Zed. It follows src/lexer.rs and src/parser.rs of the interpreter; when the
 * language changes, change this file, run `tree-sitter generate` and `tree-sitter test`.
 *
 * Two things are decided by the hand-written scanner in src/scanner.c, because they need to look
 * ahead further than a grammar rule can:
 *   _newline  a line break that ends a statement (not one inside ( ) or [ ], and not one before a
 *             line that continues the expression: `.name`, `?.`, `&&`, `||`, `??`, `+ * % < > == !=`)
 *   _concat   "the next piece belongs to the same command word": `--out={dir}/x` is one argument
 */

/// <reference types="tree-sitter-cli/dsl" />
// @ts-check

const PREC = {
  lambda: -1,
  coalesce: 1, // ??
  or: 2, // ||
  and: 3, // &&
  compare: 4, // == != < <= > >= in
  range: 5, // .. ..=
  add: 6, // + -
  multiply: 7, // * / // %
  unary: 8, // -x !x
  power: 9, // **
  postfix: 10, // x.f  x[i]  f()
};

// Reserved words are also valid after a dot (`e.in`) and as record keys (`{if: 1}`).
const KEYWORDS = [
  'let', 'fn', 'if', 'else', 'while', 'for', 'in', 'break', 'continue', 'return', 'match', 'try',
  'catch', 'finally', 'throw', 'defer', 'true', 'false', 'null',
];

const commaSep = rule => optional(seq(rule, repeat(seq(',', rule)), optional(',')));

module.exports = grammar({
  name: 'balm',

  externals: $ => [$._newline, $._concat, $._error_sentinel],

  extras: $ => [/\s/, $.comment, $._line_continuation],

  word: $ => $.identifier,

  supertypes: $ => [$.expression, $.statement, $.pattern],

  conflicts: $ => [
    // `(a, b)` and `({w, h})` are a parenthesized expression or the parameters of a lambda;
    // only the `=>` after the closing parenthesis tells.
    [$._primary, $.parameter],
    [$._primary, $.field_pattern],
    // `{name` is a block, a record with a shorthand field, or a record pattern
    [$._primary, $.field_pattern, $._shorthand],
    [$._primary, $._shorthand],
    [$.field_pattern, $._shorthand],
    [$._primary, $.pattern],
    [$.list, $.list_pattern],
    [$._primary, $.rest_pattern],
  ],

  rules: {
    source_file: $ => statements($),

    // ------------------------------------------------------------ statements

    statement: $ =>
      choice(
        $.let_statement,
        $.assignment,
        $.function_definition,
        $.while_statement,
        $.for_statement,
        $.defer_statement,
        $.expression,
      ),

    let_statement: $ => seq('let', field('pattern', $.pattern), '=', field('value', $.expression)),

    assignment: $ =>
      seq(
        field('left', $.expression),
        field('operator', choice('=', '+=', '-=', '*=', '/=')),
        field('right', $.expression),
      ),

    function_definition: $ =>
      seq('fn', field('name', $.identifier), field('parameters', $.parameters), field('body', $.block)),

    while_statement: $ => seq('while', field('condition', $.expression), field('body', $.block)),

    for_statement: $ =>
      seq(
        'for',
        field('left', $.pattern),
        optional(seq(',', field('right', $.pattern))),
        'in',
        field('iterable', $.expression),
        field('body', $.block),
      ),

    defer_statement: $ => seq('defer', $.expression),

    block: $ => seq('{', optional($._breaks), optional(statement_list($)), '}'),

    // line breaks directly after an opening brace (shared by blocks, records and record patterns,
    // which cannot be told apart yet at that point)
    _breaks: $ => repeat1($._newline),

    // -------------------------------------------------------------- patterns

    pattern: $ => choice($.identifier, $.list_pattern, $.record_pattern),

    list_pattern: $ => seq('[', commaSep(choice($.pattern, $.rest_pattern)), ']'),

    rest_pattern: $ => seq('...', $.identifier),

    record_pattern: $ => seq('{', optional($._breaks), commaSep($.field_pattern), '}'),

    field_pattern: $ =>
      seq(
        field('key', choice($.identifier, $.string, $.raw_string)),
        optional(seq(':', field('pattern', $.pattern))),
        optional(seq('=', field('default', $.expression))),
      ),

    parameters: $ => seq('(', commaSep(choice($.parameter, $.rest_pattern)), ')'),

    parameter: $ =>
      seq(
        field('name', choice($.identifier, $.list_pattern, $.record_pattern)),
        optional(seq('=', field('default', $.expression))),
      ),

    // ----------------------------------------------------------- expressions

    expression: $ =>
      choice(
        $._primary,
        $.unary_expression,
        $.binary_expression,
        $.range_expression,
        $.lambda,
        $.throw_expression,
        $.return_expression,
        $.break_expression,
        $.continue_expression,
        $.command,
      ),

    // What can be followed by `.name`, `[index]` and `(arguments)`.
    _primary: $ =>
      choice(
        $.identifier,
        $.number,
        $.string,
        $.raw_string,
        $.true,
        $.false,
        $.null,
        $.parenthesized_expression,
        $.list,
        $.record,
        $.block,
        $.if_expression,
        $.match_expression,
        $.try_expression,
        $.function_expression,
        $.command_substitution,
        $.call_expression,
        $.member_expression,
        $.index_expression,
      ),

    true: _ => 'true',
    false: _ => 'false',
    null: _ => 'null',

    parenthesized_expression: $ => seq('(', $.expression, ')'),

    list: $ => seq('[', commaSep(choice($.expression, $.spread)), ']'),

    spread: $ => seq('...', $.expression),

    // prec(1): `{}` alone is an empty record, not an empty block, and `{name}` is a record with
    // the field `name` (a name alone is short for `name: name`), not a block. Directly after `=>`
    // the interpreter reads both as blocks; here they are records everywhere, which colors alike.
    record: $ => prec(1, seq('{', optional($._breaks), commaSep(choice($.pair, $.spread, $._shorthand)), '}')),

    // a rule of its own, so that `({n}) => n` can still turn out to be a parameter pattern
    _shorthand: $ => prec.dynamic(1, $.identifier),

    pair: $ =>
      seq(
        field(
          'key',
          choice(
            $.identifier,
            alias(choice(...KEYWORDS), $.identifier),
            $.number,
            $.string,
            $.raw_string,
            $.computed_key,
          ),
        ),
        ':',
        field('value', $.expression),
      ),

    computed_key: $ => seq('[', $.expression, ']'),

    unary_expression: $ =>
      prec(PREC.unary, seq(field('operator', choice('-', '!')), field('argument', $.expression))),

    binary_expression: $ => {
      /** @type {[string, number, 'left' | 'right'][]} */
      const table = [
        ['??', PREC.coalesce, 'right'],
        ['||', PREC.or, 'left'],
        ['&&', PREC.and, 'left'],
        ['==', PREC.compare, 'left'],
        ['!=', PREC.compare, 'left'],
        ['<', PREC.compare, 'left'],
        ['<=', PREC.compare, 'left'],
        ['>', PREC.compare, 'left'],
        ['>=', PREC.compare, 'left'],
        ['in', PREC.compare, 'left'],
        ['+', PREC.add, 'left'],
        ['-', PREC.add, 'left'],
        ['*', PREC.multiply, 'left'],
        ['/', PREC.multiply, 'left'],
        ['//', PREC.multiply, 'left'],
        ['%', PREC.multiply, 'left'],
        ['**', PREC.power, 'right'],
      ];
      return choice(
        ...table.map(([operator, precedence, assoc]) =>
          (assoc === 'left' ? prec.left : prec.right)(
            precedence,
            seq(field('left', $.expression), field('operator', operator), field('right', $.expression)),
          ),
        ),
      );
    },

    range_expression: $ =>
      prec.left(
        PREC.range,
        seq(field('start', $.expression), field('operator', choice('..', '..=')), field('end', $.expression)),
      ),

    // `xs[1..]`, `xs[..2]`: a range with an open end exists only between index brackets.
    slice: $ =>
      choice(
        seq(field('start', $.expression), field('operator', choice('..', '..='))),
        seq(field('operator', choice('..', '..=')), optional(field('end', $.expression))),
      ),

    call_expression: $ =>
      prec(PREC.postfix, seq(field('function', $._primary), field('arguments', $.arguments))),

    arguments: $ => seq('(', commaSep(choice($.expression, $.spread)), ')'),

    member_expression: $ =>
      prec(
        PREC.postfix,
        seq(
          field('object', $._primary),
          field('operator', choice('.', '?.')),
          field('property', choice($.identifier, alias(choice(...KEYWORDS), $.identifier))),
        ),
      ),

    index_expression: $ =>
      prec(
        PREC.postfix,
        seq(
          field('object', $._primary),
          optional(field('operator', '?.')),
          '[',
          field('index', choice($.expression, $.slice)),
          ']',
        ),
      ),

    lambda: $ =>
      prec.right(
        PREC.lambda,
        seq(field('parameters', choice($.identifier, $.parameters)), '=>', field('body', $.expression)),
      ),

    function_expression: $ => seq('fn', field('parameters', $.parameters), field('body', $.block)),

    if_expression: $ =>
      prec.right(
        seq(
          'if',
          field('condition', $.expression),
          field('consequence', $.block),
          optional(seq('else', field('alternative', choice($.if_expression, $.block)))),
        ),
      ),

    match_expression: $ =>
      seq(
        'match',
        field('subject', $.expression),
        '{',
        repeat(choice($.match_arm, $._newline, ',', ';')),
        '}',
      ),

    match_arm: $ =>
      seq(
        field('pattern', $.expression),
        repeat(seq('|', field('pattern', $.expression))),
        optional(seq('if', field('guard', $.expression))),
        '=>',
        field('body', $.expression),
      ),

    try_expression: $ =>
      prec.right(seq('try', field('body', $.block), optional($.catch_clause), optional($.finally_clause))),

    catch_clause: $ => seq('catch', optional(field('name', $.identifier)), field('body', $.block)),

    finally_clause: $ => seq('finally', field('body', $.block)),

    throw_expression: $ => prec.right(PREC.lambda, seq('throw', $.expression)),

    return_expression: $ => prec.right(PREC.lambda, seq('return', optional($.expression))),

    break_expression: _ => 'break',

    continue_expression: _ => 'continue',

    // --------------------------------------------------------------- strings

    string: $ =>
      choice(
        seq('"', repeat(choice($.string_content, $.escape_sequence, $.interpolation)), '"'),
        seq(
          '"""',
          repeat(
            choice(
              alias($._multiline_content, $.string_content),
              alias($._multiline_quote, $.string_content),
              $.escape_sequence,
              $.interpolation,
            ),
          ),
          '"""',
        ),
      ),

    // prec(1): inside a string, `#` is not a comment and spaces are not skipped
    string_content: _ => token.immediate(prec(1, /[^"\\{\r\n]+/)),
    _multiline_content: _ => token.immediate(prec(1, /[^"\\{]+/)),
    _multiline_quote: _ => token.immediate(/"{1,2}/),

    escape_sequence: _ => token.immediate(/\\(u\{[0-9a-fA-F]+\}|x[0-9a-fA-F]{2}|\r?\n|[^\r\n])/),

    // {expr} and {expr:format} in "strings" and in commands
    interpolation: $ => seq('{', $.expression, optional($.format_spec), '}'),

    format_spec: _ => /:[^}\r\n]*/,

    // 'raw': no escapes, no interpolation
    raw_string: _ => token(choice(/'[^'\r\n]*'/, /'''([^']|'[^']|''[^'])*'''/)),

    // -------------------------------------------------------------- commands

    // `$ cmd args` and `$? cmd args` run to the end of the line
    command: $ =>
      prec.right(seq(choice(alias(/\$[ \t]+/, '$'), alias(/\$\?[ \t]+/, '$?')), $._pipeline)),

    // `$(cmd args)` and `$?(cmd args)`: line breaks inside are spaces
    command_substitution: $ => seq(choice('$(', '$?('), $._pipeline, ')'),

    // cmd args | cmd args
    _pipeline: $ => prec.right(seq($.stage, repeat(seq('|', $.stage)))),

    // one program of a pipeline: NAME=value... name arguments and redirections
    stage: $ =>
      prec.right(
        seq(
          repeat($.variable_assignment),
          field('name', $.command_name),
          repeat(choice(field('argument', $.argument), $.redirect)),
        ),
      ),

    variable_assignment: $ =>
      prec.right(
        seq(
          field('name', alias(token(prec(2, /[A-Za-z_][A-Za-z0-9_]*=/)), $.variable_name)),
          optional(field('value', alias($._joined_pieces, $.argument))),
        ),
      ),

    command_name: $ => word($),

    argument: $ => word($),

    // the value of NAME=value: pieces glued directly to the `=`
    _joined_pieces: $ => prec.right(repeat1(seq($._concat, $._piece_after))),

    _piece: $ => choice($.command_text, $.string, $.raw_string, $.interpolation),

    _piece_after: $ => choice(alias($._text_after, $.command_text), $.string, $.raw_string, $.interpolation),

    // prec(1): in a command, `+`, `==`, `.x` and names are just text
    command_text: _ => token(prec(1, /[^\s|;<>(){}"'`#][^\s|;<>(){}"'`]*/)),
    _text_after: _ => token(prec(1, /[^\s|;<>(){}"'`]+/)),

    redirect: $ =>
      prec.right(
        choice(
          seq(
            field(
              'operator',
              choice(
                '>',
                '>>',
                '<',
                '<<<',
                ...['1>', '1>>', '2>', '2>>', '&>', '&>>'].map(op => token(prec(2, op))),
              ),
            ),
            field('target', $.argument),
          ),
          field('operator', token(prec(2, '2>&1'))),
        ),
      ),

    // ---------------------------------------------------------------- tokens

    identifier: _ => /([A-Za-z_]|[^\x00-\x7F])([A-Za-z0-9_]|[^\x00-\x7F])*/,

    number: _ =>
      token(
        choice(
          /0[xX][0-9a-fA-F_]+/,
          /0[bB][01_]+/,
          /0[oO][0-7_]+/,
          /[0-9][0-9_]*(\.[0-9][0-9_]*)?([eE][+-]?[0-9]+)?/,
        ),
      ),

    comment: _ => token(/#[^\r\n]*/),

    // a backslash at the end of a command line joins the next line to it
    _line_continuation: _ => token(prec(3, /\\\r?\n/)),
  },
});

/** Statements separated by line breaks or `;`, with any number of blank lines around them. */
function statements($) {
  return seq(repeat(choice($._newline, ';')), optional(statement_list($)));
}

function statement_list($) {
  const terminator = choice($._newline, ';');
  return seq($.statement, repeat(seq(repeat1(terminator), $.statement)), repeat(terminator));
}

/** One command word: pieces written without a space between them. */
function word($) {
  return prec.right(seq($._piece, repeat(seq($._concat, $._piece_after))));
}
