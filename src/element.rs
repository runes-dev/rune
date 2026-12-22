//! The neutral element IR a template lowers to.
//!
//! The IR has six node kinds: element, component, text, expression,
//! condition and loop. It carries no HTML, DOM or framework semantics.

/// A source location, with a 1-based line and column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

impl Position {
    pub fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }

    fn to_json(&self) -> String {
        format!("{{\"line\":{},\"column\":{}}}", self.line, self.column)
    }
}

/// The value of one attribute or prop.
#[derive(Clone, Debug, PartialEq)]
pub enum AttributeValue {
    /// A quoted string, for example `class="primary"`.
    Text(String),
    /// A Python expression, for example `class={variant}`.
    Expression(String),
}

/// One attribute of an element or one prop of a component.
///
/// A bare attribute, for example `disabled`, has no value.
#[derive(Clone, Debug, PartialEq)]
pub struct Attribute {
    pub name: String,
    pub value: Option<AttributeValue>,
}

/// One node of the neutral element IR.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    /// An intrinsic element, written with a lowercase tag name.
    Element {
        tag: String,
        attributes: Vec<Attribute>,
        children: Vec<Node>,
        position: Position,
    },
    /// A component call, written with an uppercase name.
    Component {
        name: String,
        props: Vec<Attribute>,
        children: Vec<Node>,
        position: Position,
    },
    /// Literal text between tags.
    Text { value: String, position: Position },
    /// A Python expression inside braces.
    Expression { source: String, position: Position },
    /// A Python `if` and optional `else` inside braces.
    Condition {
        condition: String,
        then_body: Vec<Node>,
        else_body: Vec<Node>,
        position: Position,
    },
    /// A Python `for` inside braces.
    Loop {
        target: String,
        iterable: String,
        body: Vec<Node>,
        position: Position,
    },
}

impl Node {
    /// Serializes this node as one JSON object.
    pub fn to_json(&self) -> String {
        match self {
            Node::Element {
                tag,
                attributes,
                children,
                position,
            } => format!(
                "{{\"kind\":\"element\",\"tag\":{},\"attributes\":{},\"children\":{},\"position\":{}}}",
                string(tag),
                attributes_json(attributes),
                nodes_json(children),
                position.to_json()
            ),
            Node::Component {
                name,
                props,
                children,
                position,
            } => format!(
                "{{\"kind\":\"component\",\"name\":{},\"props\":{},\"children\":{},\"position\":{}}}",
                string(name),
                attributes_json(props),
                nodes_json(children),
                position.to_json()
            ),
            Node::Text { value, position } => format!(
                "{{\"kind\":\"text\",\"value\":{},\"position\":{}}}",
                string(value),
                position.to_json()
            ),
            Node::Expression { source, position } => format!(
                "{{\"kind\":\"expression\",\"source\":{},\"position\":{}}}",
                string(source),
                position.to_json()
            ),
            Node::Condition {
                condition,
                then_body,
                else_body,
                position,
            } => format!(
                "{{\"kind\":\"condition\",\"condition\":{},\"then\":{},\"else\":{},\"position\":{}}}",
                string(condition),
                nodes_json(then_body),
                nodes_json(else_body),
                position.to_json()
            ),
            Node::Loop {
                target,
                iterable,
                body,
                position,
            } => format!(
                "{{\"kind\":\"loop\",\"target\":{},\"iterable\":{},\"body\":{},\"position\":{}}}",
                string(target),
                string(iterable),
                nodes_json(body),
                position.to_json()
            ),
        }
    }
}

/// Serializes a lowered template as one JSON array of nodes.
///
/// A fragment contributes no node of its own, so its children are the
/// nodes of the array.
pub fn to_json(nodes: &[Node]) -> String {
    nodes_json(nodes)
}

/// A render adapter decides the output format of the neutral IR.
pub trait Renderer {
    fn render(&self, nodes: &[Node]) -> String;
}

/// The console adapter: markup text such as `<p>hi</p>`.
#[derive(Debug, Default)]
pub struct TextRenderer;

impl Renderer for TextRenderer {
    fn render(&self, nodes: &[Node]) -> String {
        to_text(nodes)
    }
}

/// The IR adapter: the JSON form used by `--emit-ir`.
#[derive(Debug, Default)]
pub struct JsonRenderer;

impl Renderer for JsonRenderer {
    fn render(&self, nodes: &[Node]) -> String {
        to_json(nodes)
    }
}

/// Whether a tree is fully literal, so it can be rendered at compile time.
pub fn is_static(nodes: &[Node]) -> bool {
    renderable(nodes, false)
}

/// Whether a tree can be rendered natively at run time: literal structure
/// with optional expression leaves.
pub fn is_renderable(nodes: &[Node]) -> bool {
    renderable(nodes, true)
}

fn renderable(nodes: &[Node], expressions: bool) -> bool {
    nodes.iter().all(|node| match node {
        Node::Text { .. } => true,
        Node::Expression { .. } => expressions,
        Node::Element {
            attributes,
            children,
            ..
        } => {
            attributes
                .iter()
                .all(|attribute| !matches!(attribute.value, Some(AttributeValue::Expression(_))))
                && renderable(children, expressions)
        }
        Node::Condition {
            then_body,
            else_body,
            ..
        } => {
            expressions && renderable(then_body, expressions) && renderable(else_body, expressions)
        }
        Node::Loop { body, .. } => expressions && renderable(body, expressions),
        Node::Component { children, .. } => expressions && renderable(children, expressions),
        _ => false,
    })
}

/// Renders a lowered template as markup for a console.
pub fn to_text(nodes: &[Node]) -> String {
    nodes.iter().map(Node::to_text).collect()
}

impl Node {
    /// Renders this node as markup, for example `<p class="note">hi</p>`.
    pub fn to_text(&self) -> String {
        match self {
            Node::Element {
                tag,
                attributes,
                children,
                ..
            } => {
                let attributes = attributes_text(attributes);
                let children: String = children.iter().map(Node::to_text).collect();
                if children.is_empty() {
                    format!("<{tag}{attributes} />")
                } else {
                    format!("<{tag}{attributes}>{children}</{tag}>")
                }
            }
            Node::Component {
                name,
                props,
                children,
                ..
            } => {
                let props = attributes_text(props);
                let children: String = children.iter().map(Node::to_text).collect();
                if children.is_empty() {
                    format!("<{name}{props} />")
                } else {
                    format!("<{name}{props}>{children}</{name}>")
                }
            }
            Node::Text { value, .. } => value.clone(),
            Node::Expression { source, .. } => format!("{{{source}}}"),
            Node::Condition {
                condition,
                then_body,
                else_body,
                ..
            } => {
                let then_text: String = then_body.iter().map(Node::to_text).collect();
                let else_text: String = else_body.iter().map(Node::to_text).collect();
                if else_text.is_empty() {
                    format!("{{if {condition}: {then_text}}}")
                } else {
                    format!("{{if {condition}: {then_text} else: {else_text}}}")
                }
            }
            Node::Loop {
                target,
                iterable,
                body,
                ..
            } => {
                let body: String = body.iter().map(Node::to_text).collect();
                format!("{{for {target} in {iterable}: {body}}}")
            }
        }
    }
}

fn attributes_text(attributes: &[Attribute]) -> String {
    attributes
        .iter()
        .map(|attribute| match &attribute.value {
            None => format!(" {}", attribute.name),
            Some(AttributeValue::Text(value)) => format!(" {}=\"{value}\"", attribute.name),
            Some(AttributeValue::Expression(source)) => {
                format!(" {}={{{source}}}", attribute.name)
            }
        })
        .collect()
}

fn nodes_json(nodes: &[Node]) -> String {
    let items: Vec<String> = nodes.iter().map(Node::to_json).collect();
    format!("[{}]", items.join(","))
}

fn attributes_json(attributes: &[Attribute]) -> String {
    let items: Vec<String> = attributes.iter().map(attribute_json).collect();
    format!("[{}]", items.join(","))
}

fn attribute_json(attribute: &Attribute) -> String {
    let value = match &attribute.value {
        Some(AttributeValue::Text(text)) => {
            format!("{{\"kind\":\"text\",\"value\":{}}}", string(text))
        }
        Some(AttributeValue::Expression(source)) => {
            format!("{{\"kind\":\"expression\",\"source\":{}}}", string(source))
        }
        None => "null".to_string(),
    };
    format!(
        "{{\"name\":{},\"value\":{}}}",
        string(&attribute.name),
        value
    )
}

fn string(value: &str) -> String {
    let mut output = String::from("\"");
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            control if control <= '\u{1f}' => {
                output.push_str(&format!("\\u{:04x}", control as u32));
            }
            other => output.push(other),
        }
    }
    output.push('"');
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn position(line: usize, column: usize) -> Position {
        Position::new(line, column)
    }

    #[test]
    fn test_position_is_one_based() {
        assert_eq!(position(3, 12).to_json(), "{\"line\":3,\"column\":12}");
    }

    #[test]
    fn test_text_node_lowers_to_text() {
        let node = Node::Text {
            value: "No users".to_string(),
            position: position(4, 20),
        };
        assert_eq!(
            node.to_json(),
            "{\"kind\":\"text\",\"value\":\"No users\",\"position\":{\"line\":4,\"column\":20}}"
        );
    }

    #[test]
    fn test_expression_node_keeps_python_source() {
        let node = Node::Expression {
            source: "index + 1".to_string(),
            position: position(5, 21),
        };
        assert_eq!(
            node.to_json(),
            "{\"kind\":\"expression\",\"source\":\"index + 1\",\"position\":{\"line\":5,\"column\":21}}"
        );
    }

    #[test]
    fn test_element_node_carries_attributes_and_children() {
        let node = Node::Element {
            tag: "button".to_string(),
            attributes: vec![
                Attribute {
                    name: "class".to_string(),
                    value: Some(AttributeValue::Text("primary".to_string())),
                },
                Attribute {
                    name: "disabled".to_string(),
                    value: None,
                },
            ],
            children: vec![Node::Expression {
                source: "label".to_string(),
                position: position(3, 51),
            }],
            position: position(3, 12),
        };
        assert_eq!(
            node.to_json(),
            concat!(
                "{\"kind\":\"element\",\"tag\":\"button\",",
                "\"attributes\":[",
                "{\"name\":\"class\",\"value\":{\"kind\":\"text\",\"value\":\"primary\"}},",
                "{\"name\":\"disabled\",\"value\":null}",
                "],",
                "\"children\":[",
                "{\"kind\":\"expression\",\"source\":\"label\",\"position\":{\"line\":3,\"column\":51}}",
                "],",
                "\"position\":{\"line\":3,\"column\":12}}"
            )
        );
    }

    #[test]
    fn test_component_node_uses_props() {
        let node = Node::Component {
            name: "AdminBadge".to_string(),
            props: vec![Attribute {
                name: "size".to_string(),
                value: Some(AttributeValue::Expression("large".to_string())),
            }],
            children: Vec::new(),
            position: position(5, 17),
        };
        assert_eq!(
            node.to_json(),
            concat!(
                "{\"kind\":\"component\",\"name\":\"AdminBadge\",",
                "\"props\":[{\"name\":\"size\",\"value\":{\"kind\":\"expression\",\"source\":\"large\"}}],",
                "\"children\":[],",
                "\"position\":{\"line\":5,\"column\":17}}"
            )
        );
    }

    #[test]
    fn test_condition_node_holds_both_branches() {
        let node = Node::Condition {
            condition: "user.is_admin".to_string(),
            then_body: vec![Node::Component {
                name: "AdminBadge".to_string(),
                props: Vec::new(),
                children: Vec::new(),
                position: position(5, 17),
            }],
            else_body: vec![Node::Component {
                name: "UserBadge".to_string(),
                props: Vec::new(),
                children: Vec::new(),
                position: position(7, 17),
            }],
            position: position(4, 9),
        };
        assert_eq!(
            node.to_json(),
            concat!(
                "{\"kind\":\"condition\",\"condition\":\"user.is_admin\",",
                "\"then\":[{\"kind\":\"component\",\"name\":\"AdminBadge\",\"props\":[],\"children\":[],\"position\":{\"line\":5,\"column\":17}}],",
                "\"else\":[{\"kind\":\"component\",\"name\":\"UserBadge\",\"props\":[],\"children\":[],\"position\":{\"line\":7,\"column\":17}}],",
                "\"position\":{\"line\":4,\"column\":9}}"
            )
        );
    }

    #[test]
    fn test_loop_node_holds_target_iterable_and_body() {
        let node = Node::Loop {
            target: "index, member".to_string(),
            iterable: "enumerate(users)".to_string(),
            body: vec![Node::Element {
                tag: "li".to_string(),
                attributes: Vec::new(),
                children: Vec::new(),
                position: position(9, 29),
            }],
            position: position(8, 25),
        };
        assert_eq!(
            node.to_json(),
            concat!(
                "{\"kind\":\"loop\",\"target\":\"index, member\",\"iterable\":\"enumerate(users)\",",
                "\"body\":[{\"kind\":\"element\",\"tag\":\"li\",\"attributes\":[],\"children\":[],\"position\":{\"line\":9,\"column\":29}}],",
                "\"position\":{\"line\":8,\"column\":25}}"
            )
        );
    }

    #[test]
    fn test_template_is_a_json_array_of_nodes() {
        let nodes = vec![Node::Text {
            value: "a".to_string(),
            position: position(1, 1),
        }];
        assert_eq!(
            to_json(&nodes),
            "[{\"kind\":\"text\",\"value\":\"a\",\"position\":{\"line\":1,\"column\":1}}]"
        );
    }

    #[test]
    fn test_empty_template_is_an_empty_array() {
        assert_eq!(to_json(&[]), "[]");
    }

    #[test]
    fn test_static_tree_has_no_dynamic_nodes() {
        let nodes = vec![Node::Element {
            tag: "p".to_string(),
            attributes: vec![Attribute {
                name: "class".to_string(),
                value: Some(AttributeValue::Text("note".to_string())),
            }],
            children: vec![Node::Text {
                value: "hi".to_string(),
                position: position(1, 1),
            }],
            position: position(1, 1),
        }];
        assert!(is_static(&nodes));
    }

    #[test]
    fn test_static_tree_rejects_an_expression() {
        let nodes = vec![Node::Element {
            tag: "p".to_string(),
            attributes: Vec::new(),
            children: vec![Node::Expression {
                source: "label".to_string(),
                position: position(1, 1),
            }],
            position: position(1, 1),
        }];
        assert!(!is_static(&nodes));
        assert!(is_renderable(&nodes));
        assert!(!is_static(&[Node::Component {
            name: "Badge".to_string(),
            props: Vec::new(),
            children: Vec::new(),
            position: position(1, 1),
        }]));
        assert!(!is_static(&[Node::Condition {
            condition: "x".to_string(),
            then_body: Vec::new(),
            else_body: Vec::new(),
            position: position(1, 1),
        }]));
        assert!(!is_static(&[Node::Loop {
            target: "x".to_string(),
            iterable: "xs".to_string(),
            body: Vec::new(),
            position: position(1, 1),
        }]));
        assert!(!is_static(&[Node::Element {
            tag: "p".to_string(),
            attributes: vec![Attribute {
                name: "class".to_string(),
                value: Some(AttributeValue::Expression("variant".to_string())),
            }],
            children: Vec::new(),
            position: position(1, 1),
        }]));
    }

    #[test]
    fn test_loop_is_renderable_but_not_static() {
        let node = Node::Loop {
            target: "item".to_string(),
            iterable: "[1, 2]".to_string(),
            body: vec![Node::Expression {
                source: "item".to_string(),
                position: position(1, 1),
            }],
            position: position(1, 1),
        };
        assert!(!is_static(std::slice::from_ref(&node)));
        assert!(is_renderable(&[node]));
    }

    #[test]
    fn test_condition_is_renderable_but_not_static() {
        let node = Node::Condition {
            condition: "active".to_string(),
            then_body: vec![Node::Text {
                value: "on".to_string(),
                position: position(1, 1),
            }],
            else_body: vec![Node::Text {
                value: "off".to_string(),
                position: position(1, 1),
            }],
            position: position(1, 1),
        };
        assert!(!is_static(std::slice::from_ref(&node)));
        assert!(is_renderable(&[node]));
    }

    #[test]
    fn test_render_adapters_share_one_tree() {
        let nodes = vec![Node::Element {
            tag: "p".to_string(),
            attributes: Vec::new(),
            children: vec![Node::Text {
                value: "hi".to_string(),
                position: position(1, 1),
            }],
            position: position(1, 1),
        }];
        assert_eq!(TextRenderer.render(&nodes), "<p>hi</p>");
        assert_eq!(
            JsonRenderer.render(&nodes),
            "[{\"kind\":\"element\",\"tag\":\"p\",\"attributes\":[],\"children\":[{\"kind\":\"text\",\"value\":\"hi\",\"position\":{\"line\":1,\"column\":1}}],\"position\":{\"line\":1,\"column\":1}}]"
        );
    }

    #[test]
    fn test_text_render_is_markup() {
        let nodes = vec![Node::Element {
            tag: "p".to_string(),
            attributes: vec![Attribute {
                name: "class".to_string(),
                value: Some(AttributeValue::Text("note".to_string())),
            }],
            children: vec![Node::Text {
                value: "hi".to_string(),
                position: position(1, 1),
            }],
            position: position(1, 1),
        }];
        assert_eq!(to_text(&nodes), "<p class=\"note\">hi</p>");
    }

    #[test]
    fn test_text_render_of_a_self_closing_element() {
        let node = Node::Element {
            tag: "br".to_string(),
            attributes: Vec::new(),
            children: Vec::new(),
            position: position(1, 1),
        };
        assert_eq!(node.to_text(), "<br />");
    }

    #[test]
    fn test_text_render_of_a_component() {
        let node = Node::Component {
            name: "Badge".to_string(),
            props: vec![Attribute {
                name: "size".to_string(),
                value: Some(AttributeValue::Expression("large".to_string())),
            }],
            children: Vec::new(),
            position: position(1, 1),
        };
        assert_eq!(node.to_text(), "<Badge size={large} />");
    }

    #[test]
    fn test_text_render_of_a_bare_attribute() {
        let node = Node::Element {
            tag: "input".to_string(),
            attributes: vec![Attribute {
                name: "disabled".to_string(),
                value: None,
            }],
            children: Vec::new(),
            position: position(1, 1),
        };
        assert_eq!(node.to_text(), "<input disabled />");
    }

    #[test]
    fn test_text_render_of_an_expression() {
        let node = Node::Expression {
            source: "index + 1".to_string(),
            position: position(1, 1),
        };
        assert_eq!(node.to_text(), "{index + 1}");
    }

    #[test]
    fn test_text_render_of_a_condition() {
        let node = Node::Condition {
            condition: "active".to_string(),
            then_body: vec![Node::Text {
                value: "on".to_string(),
                position: position(1, 1),
            }],
            else_body: vec![Node::Text {
                value: "off".to_string(),
                position: position(1, 1),
            }],
            position: position(1, 1),
        };
        assert_eq!(node.to_text(), "{if active: on else: off}");
    }

    #[test]
    fn test_text_render_of_a_loop() {
        let node = Node::Loop {
            target: "item".to_string(),
            iterable: "items".to_string(),
            body: vec![Node::Text {
                value: "x".to_string(),
                position: position(1, 1),
            }],
            position: position(1, 1),
        };
        assert_eq!(node.to_text(), "{for item in items: x}");
    }

    #[test]
    fn test_string_escapes_json_characters() {
        assert_eq!(
            string("quote \" backslash \\ newline \n return \r tab \t control \u{1} kept é <"),
            "\"quote \\\" backslash \\\\ newline \\n return \\r tab \\t control \\u0001 kept é <\""
        );
    }
}
