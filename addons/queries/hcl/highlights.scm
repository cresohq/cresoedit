(comment) @comment

(identifier) @variable
(attribute (identifier) @property)
(get_attr (identifier) @property)
(function_call (identifier) @function)
(block . (identifier) @keyword)

[(bool_lit)] @boolean
(null_lit) @constant
(numeric_lit) @number

[(string_lit) (template_literal)] @string
[(quoted_template_start) (quoted_template_end) (heredoc_identifier)] @string
[(template_interpolation_start) (template_interpolation_end)
 (template_directive_start) (template_directive_end)] @punctuation.special

["for" "in" "if" "else" "endif" "endfor"] @keyword
["=" "==" "!=" "!" "+" "-" "*" "/" "%" "<" "<=" ">" ">=" "&&" "||" "?" "=>"] @operator
["(" ")" (block_start) (block_end) (object_start) (object_end) (tuple_start) (tuple_end)] @punctuation.bracket
["," "." ":"] @punctuation.delimiter
