(function_definition
  body: (block
    "{"
    (_)* @function.inside
    "}")) @function.around

(function_expression
  body: (block
    "{"
    (_)* @function.inside
    "}")) @function.around

(comment)+ @comment.around
