(comment) @annotation

(function_definition
  "fn" @context
  name: (identifier) @name) @item

; let helper = x => ...   at the top level
(source_file
  (let_statement
    "let" @context
    pattern: (identifier) @name
    value: [
      (lambda)
      (function_expression)
    ]) @item)
