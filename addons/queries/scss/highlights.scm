; SCSS highlighting for CresoEdit: the CSS captures plus SCSS syntax.
; The editor keeps the first capture of a node, so specific patterns come first.

[(comment) (js_comment)] @comment

; Variables and custom properties
((property_name) @variable
 (#match? @variable "^([a-zA-Z_]+[.])?[$]|^--"))
((plain_value) @variable
 (#match? @variable "^--"))
(variable) @variable

; Mixins, functions, and placeholders
(mixin_statement name: (identifier) @function)
(function_statement name: (identifier) @function)
(include_statement (identifier) @function)
(function_name) @function
(placeholder) @type
(parameter . (variable) @variable.special)
(argument name: (variable) @variable.special)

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

; Interpolation
(interpolation ["#{" "}"] @punctuation.special)

; At-rules and control flow
[
  "@media"
  "@import"
  "@charset"
  "@namespace"
  "@supports"
  "@keyframes"
  "@use"
  "@forward"
  "@mixin"
  "@include"
  "@function"
  "@return"
  "@extend"
  "@error"
  "@warn"
  "@debug"
  "@at-root"
  "@if"
  "@else"
  "@each"
  "@for"
  "@while"
] @keyword
(else_if_clause "if" @keyword)
(each_statement "in" @keyword)
(for_statement ["from" "through"] @keyword)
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

; Values
(string_value) @string
(color_value) @string.special
(integer_value) @number
(float_value) @number
(unit) @type
(keyword_query) @function

; Punctuation
["(" ")" "[" "]" "{" "}"] @punctuation.bracket
["#" "," ":" "::" ";" "."] @punctuation.delimiter
