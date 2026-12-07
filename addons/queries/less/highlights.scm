; LESS highlighting for CresoEdit: the CSS captures plus LESS syntax.
; The editor keeps the first capture of a node, so specific patterns come first.

[(comment) (js_comment)] @comment

; Variables and custom properties
((property_name) @variable
 (#match? @variable "^([a-zA-Z_]+[.])?@|^--"))
((plain_value) @variable
 (#match? @variable "^--"))
(variable) @variable
(property_value (property_name) @variable)
(value_value (property_name) @variable)
(interpolation (identifier) @variable)
(rest_parameter (variable) @variable.special)
(parameter . (variable) @variable.special)

; Mixins and guards
(mixin_definition (class_name) @function)
(mixin_statement (function_name (class_name) @function))
(function_name) @function
(when_condition "when" @keyword)
(each_statement "each" @keyword)

; Selectors
(tag_name) @tag
(nesting_selector) @tag
(universal_selector) @tag
(attribute_selector (plain_value) @string)
(pseudo_element_selector (tag_name) @attribute)
(pseudo_class_selector (class_name) @attribute)
(class_name) @property
(id_name) @property
(namespace_name) @property
(property_name) @property
(feature_name) @property
(attribute_name) @attribute
(keyframes_name) @type
":extend" @keyword

; Interpolation
(interpolation ["@{" "}"] @punctuation.special)
(property_value ["$" "${" "}"] @punctuation.special)
"@@" @punctuation.special

; At-rules
[
  "@media"
  "@import"
  "@charset"
  "@namespace"
  "@supports"
  "@keyframes"
  "@plugin"
] @keyword
(at_keyword) @keyword
(to) @keyword
(from) @keyword
(important) @keyword

; Operators
[
  "~" ">" "+" "-" "*" "/" "=" "==" "!=" "<" "<=" ">="
  "^=" "|=" "~=" "$=" "*="
  "and" "or" "not" "only"
] @operator
(merge_identifier) @operator

; Values
(string_value) @string
(color_value) @string.special
(integer_value) @number
(float_value) @number
(unit) @type
(keyword_query) @function

; Punctuation
["(" ")" "[" "]" "{" "}"] @punctuation.bracket
["#" "," ":" "::" ";" "." "..."] @punctuation.delimiter
