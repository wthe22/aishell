; Syntax highlighting for Balm.
; General rules come first: when several patterns match the same node, the last one wins.

(identifier) @variable

; provided by the interpreter
((identifier) @variable.special
  (#any-of? @variable.special "env" "args"))

(comment) @comment

; ---------------------------------------------------------------- literals

(number) @number

[
  (true)
  (false)
] @boolean

(null) @constant.builtin

(string) @string

(raw_string) @string

(escape_sequence) @string.escape

; ------------------------------------------------------------------- names

(member_expression
  property: (identifier) @property)

(pair
  key: (identifier) @property)

; {host: h} renames: `host` is the field, `h` the variable
(field_pattern
  key: (identifier) @property
  pattern: (_))

(parameter
  name: (identifier) @variable.parameter)

(parameters
  (rest_pattern
    (identifier) @variable.parameter))

(lambda
  parameters: (identifier) @variable.parameter)

(function_definition
  name: (identifier) @function)

(call_expression
  function: (identifier) @function)

; x.f(a) is f(x, a): a method call is a function call
(call_expression
  function: (member_expression
    property: (identifier) @function.method))

; ---------------------------------------------------------------- keywords

[
  "let"
  "fn"
  "if"
  "else"
  "while"
  "for"
  "in"
  "match"
  "try"
  "catch"
  "finally"
  "throw"
  "defer"
  "return"
] @keyword

[
  (break_expression)
  (continue_expression)
] @keyword

; ------------------------------------------------------------- punctuation

[
  "+"
  "-"
  "*"
  "/"
  "//"
  "%"
  "**"
  "=="
  "!="
  "<"
  "<="
  ">"
  ">="
  "&&"
  "||"
  "!"
  "??"
  "?."
  ".."
  "..="
  "="
  "+="
  "-="
  "*="
  "/="
  "=>"
  "..."
  "|"
] @operator

[
  "("
  ")"
  "["
  "]"
  "{"
  "}"
] @punctuation.bracket

[
  ","
  ";"
  ":"
  "."
] @punctuation.delimiter

; ---------------------------------------------------------------- commands

; $ git status     $?(cargo test)
(command
  [
    "$"
    "$?"
  ] @punctuation.special)

(command_substitution
  [
    "$("
    "$?("
    ")"
  ] @punctuation.special)

(command_name) @function

; --flags stand out from plain arguments
((command_text) @constant
  (#match? @constant "^-"))

(variable_name) @property

(redirect
  operator: _ @operator)

; ----------------------------------------------------------- interpolation

; "hi {name:>10}" and `$ cp {files} dest/`: code inside text
(interpolation) @embedded

(interpolation
  "{" @punctuation.special
  "}" @punctuation.special)

(format_spec) @string.special
