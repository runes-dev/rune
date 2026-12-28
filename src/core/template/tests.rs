use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn zero() -> Position {
        Position::new(0, 0)
    }

    fn tag(name: &str, children: Vec<Node>) -> Node {
        tag_with(name, Vec::new(), children)
    }

    fn tag_with(name: &str, attributes: Vec<Attribute>, children: Vec<Node>) -> Node {
        Node::Element {
            tag: name.to_string(),
            attributes,
            children,
            position: zero(),
        }
    }

    fn component(name: &str, props: Vec<Attribute>, children: Vec<Node>) -> Node {
        Node::Component {
            name: name.to_string(),
            props,
            children,
            position: zero(),
        }
    }

    fn text(value: &str) -> Node {
        Node::Text {
            value: value.to_string(),
            position: zero(),
        }
    }

    fn expression(source: &str) -> Node {
        Node::Expression {
            source: source.to_string(),
            position: zero(),
        }
    }

    fn condition(condition: &str, then_body: Vec<Node>, else_body: Vec<Node>) -> Node {
        Node::Condition {
            condition: condition.to_string(),
            then_body,
            else_body,
            position: zero(),
        }
    }

    fn loop_node(target: &str, iterable: &str, body: Vec<Node>) -> Node {
        Node::Loop {
            target: target.to_string(),
            iterable: iterable.to_string(),
            body,
            position: zero(),
        }
    }

    fn attribute(name: &str, value: Option<AttributeValue>) -> Attribute {
        Attribute {
            name: name.to_string(),
            value,
        }
    }

    fn shape(nodes: &[Node]) -> Vec<Node> {
        nodes.iter().map(shape_node).collect()
    }

    fn shape_node(node: &Node) -> Node {
        match node {
            Node::Element {
                tag,
                attributes,
                children,
                ..
            } => Node::Element {
                tag: tag.clone(),
                attributes: attributes.clone(),
                children: shape(children),
                position: zero(),
            },
            Node::Component {
                name,
                props,
                children,
                ..
            } => Node::Component {
                name: name.clone(),
                props: props.clone(),
                children: shape(children),
                position: zero(),
            },
            Node::Text { value, .. } => text(value),
            Node::Expression { source, .. } => expression(source),
            Node::Condition {
                condition: value,
                then_body,
                else_body,
                ..
            } => condition(value, shape(then_body), shape(else_body)),
            Node::Loop {
                target,
                iterable,
                body,
                ..
            } => loop_node(target, iterable, shape(body)),
        }
    }

    fn one(source: &str) -> Vec<Node> {
        let extracted = extract(source);
        assert_eq!(
            extracted.templates.len(),
            1,
            "expected one template, source: {:?}",
            extracted.source
        );
        extracted.templates.into_iter().next().unwrap()
    }

    #[test]
    fn test_tidy_trims_trailing_whitespace() {
        assert_eq!(tidy("<p>hi</p>  \n  <b>x</b>\t"), "<p>hi</p>\n<b>x</b>");
    }

    #[test]
    fn test_tidy_keeps_an_aligned_template() {
        assert_eq!(tidy("<p>\n  Hello\n</p>"), "<p>\n    Hello\n</p>");
    }

    #[test]
    fn test_tidy_indents_statement_bodies() {
        let source = "<header>\n  {\n      if user.is_admin:\n          <AdminBadge />\n      else:\n          <UserBadge />\n  }\n</header>";
        let expected = "<header>\n    {\n        if user.is_admin:\n            <AdminBadge />\n        else:\n            <UserBadge />\n    }\n</header>";
        assert_eq!(tidy(source), expected);
    }

    #[test]
    fn test_tidy_at_aligns_on_a_base_indent() {
        assert_eq!(
            tidy_at("<p>\n            <b>x</b>\n        </p>", 4),
            "<p>\n        <b>x</b>\n    </p>"
        );
    }

    #[test]
    fn test_tidy_at_keeps_relative_indentation() {
        assert_eq!(
            tidy_at("<header>\n      <p>hi</p>\n  </header>", 0),
            "<header>\n    <p>hi</p>\n</header>"
        );
    }

    #[test]
    fn test_tidy_collapses_spaces_between_attributes() {
        assert_eq!(
            tidy("<p   class=\"a\"   disabled  >hi</p>"),
            "<p class=\"a\" disabled>hi</p>"
        );
        assert_eq!(tidy("<br   />"), "<br />");
    }

    #[test]
    fn test_tidy_keeps_expression_spaces() {
        assert_eq!(tidy("<p class={a + b} >"), "<p class={a + b}>");
    }

    #[test]
    fn test_tidy_keeps_text_spacing() {
        assert_eq!(tidy("<p>a   b</p>"), "<p>a   b</p>");
    }

    #[test]
    fn test_tidy_drops_blank_lines() {
        assert_eq!(tidy("<p>\n\n  Hello\n\n</p>"), "<p>\n    Hello\n</p>");
    }

    #[test]
    fn test_tidy_keeps_one_line_per_tag() {
        assert_eq!(
            tidy("<header>\n  <p>hi</p>\n  <b>x</b>\n</header>"),
            "<header>\n    <p>hi</p>\n    <b>x</b>\n</header>"
        );
    }

    #[test]
    fn test_tidy_squeezes_spaces_before_a_tag_end() {
        assert_eq!(tidy("<p >hi</p >"), "<p>hi</p>");
        assert_eq!(tidy("<input value={x} >"), "<input value={x}>");
    }

    #[test]
    fn test_tidy_keeps_a_greater_than_in_text() {
        assert_eq!(tidy("<p>a > b and 1 < 2</p>"), "<p>a > b and 1 < 2</p>");
    }

    #[test]
    fn test_tidy_keeps_a_greater_than_in_an_attribute_string() {
        assert_eq!(tidy("<p class=\"a>b\" ></p>"), "<p class=\"a>b\"></p>");
    }

    #[test]
    fn test_extract_reads_an_element_with_text() {
        let nodes = one("def Message():\n    return <p>No users</p>\n");
        assert_eq!(shape(&nodes), vec![tag("p", vec![text("No users")])]);
    }

    #[test]
    fn test_extract_replaces_the_template_with_a_marker() {
        let extracted = extract("x = <p>hi</p>\ny = 1\n");
        assert_eq!(extracted.source, "x = __rune_element_0__(0)\ny = 1\n");
        assert_eq!(extracted.templates.len(), 1);
    }

    #[test]
    fn test_extract_reads_every_attribute_form() {
        let nodes = one("x = <input class=\"field\" value={value} disabled />\n");
        assert_eq!(
            shape(&nodes),
            vec![tag_with(
                "input",
                vec![
                    attribute("class", Some(AttributeValue::Text("field".to_string()))),
                    attribute(
                        "value",
                        Some(AttributeValue::Expression("value".to_string()))
                    ),
                    attribute("disabled", None),
                ],
                Vec::new()
            )]
        );
    }

    #[test]
    fn test_extract_reads_a_component() {
        let nodes = one("x = <AdminBadge size={large} />\n");
        assert_eq!(
            shape(&nodes),
            vec![component(
                "AdminBadge",
                vec![attribute(
                    "size",
                    Some(AttributeValue::Expression("large".to_string()))
                )],
                Vec::new()
            )]
        );
    }

    #[test]
    fn test_extract_reads_a_fragment() {
        let nodes = one("x = <><dt>{name}</dt><dd>{value}</dd></>\n");
        assert_eq!(
            shape(&nodes),
            vec![
                tag("dt", vec![expression("name")]),
                tag("dd", vec![expression("value")]),
            ]
        );
    }

    #[test]
    fn test_extract_reads_an_empty_fragment() {
        let nodes = one("x = <></>\n");
        assert!(nodes.is_empty());
    }

    #[test]
    fn test_extract_reads_a_self_closing_element() {
        let nodes = one("x = <br />\n");
        assert_eq!(shape(&nodes), vec![tag("br", Vec::new())]);
    }

    #[test]
    fn test_extract_normalizes_multiline_text() {
        let nodes = one("x = <p>\n  Hello\n  world\n</p>\n");
        assert_eq!(shape(&nodes), vec![tag("p", vec![text("Hello world")])]);
    }

    #[test]
    fn test_extract_keeps_inline_text_between_elements() {
        let nodes = one("x = <div><p>a</p> <p>b</p></div>\n");
        assert_eq!(
            shape(&nodes),
            vec![tag(
                "div",
                vec![
                    tag("p", vec![text("a")]),
                    text(" "),
                    tag("p", vec![text("b")])
                ]
            )]
        );
    }

    #[test]
    fn test_extract_reads_a_condition() {
        let source = "def Header(user):\n    return <header>\n        {\n            if user.is_admin:\n                <AdminBadge />\n            else:\n                <UserBadge />\n        }\n    </header>\n";
        let nodes = one(source);
        assert_eq!(
            shape(&nodes),
            vec![tag(
                "header",
                vec![condition(
                    "user.is_admin",
                    vec![component("AdminBadge", Vec::new(), Vec::new())],
                    vec![component("UserBadge", Vec::new(), Vec::new())],
                )]
            )]
        );
    }

    #[test]
    fn test_extract_reads_a_loop() {
        let source = "def UserList(users):\n    return <ul>\n        {\n            for user in users:\n                <li>{user.name}</li>\n        }\n    </ul>\n";
        let nodes = one(source);
        assert_eq!(
            shape(&nodes),
            vec![tag(
                "ul",
                vec![loop_node(
                    "user",
                    "users",
                    vec![tag("li", vec![expression("user.name")])]
                )]
            )]
        );
    }

    #[test]
    fn test_extract_reads_nested_control_flow() {
        let source = "def Dashboard(user, users):\n    return <main>\n        <h1>{user.name}</h1>\n        {\n            if not users:\n                <p>No users</p>\n            else:\n                <ul>\n                    {\n                        for index, member in enumerate(users):\n                            <li>{index + 1}: {member.name}</li>\n                    }\n                </ul>\n        }\n    </main>\n";
        let nodes = one(source);
        let Node::Element {
            tag: main_tag,
            children,
            ..
        } = &nodes[0]
        else {
            panic!("expected a main element");
        };
        assert_eq!(main_tag, "main");
        assert_eq!(
            shape(std::slice::from_ref(&children[0])),
            vec![tag("h1", vec![expression("user.name")])]
        );
        let Node::Condition {
            condition: tested,
            then_body,
            else_body,
            ..
        } = &children[1]
        else {
            panic!("expected a condition");
        };
        assert_eq!(tested, "not users");
        assert_eq!(shape(then_body), vec![tag("p", vec![text("No users")])]);
        let Node::Element {
            tag: ul_tag,
            children: ul_children,
            ..
        } = &else_body[0]
        else {
            panic!("expected an ul element");
        };
        assert_eq!(ul_tag, "ul");
        assert_eq!(
            shape(std::slice::from_ref(&ul_children[0])),
            vec![loop_node(
                "index, member",
                "enumerate(users)",
                vec![tag(
                    "li",
                    vec![
                        expression("index + 1"),
                        text(": "),
                        expression("member.name"),
                    ]
                )]
            )]
        );
    }

    #[test]
    fn test_extract_keeps_python_comparisons() {
        for source in ["if n < 2:\n    return n\n", "x = a<b\n"] {
            let extracted = extract(source);
            assert!(extracted.templates.is_empty(), "source: {source:?}");
            assert_eq!(extracted.source, source);
        }
    }

    #[test]
    fn test_extract_ignores_templates_in_strings_and_comments() {
        let source = "x = \"<p>hi</p>\"\n# <p>hi</p>\n";
        let extracted = extract(source);
        assert!(extracted.templates.is_empty());
        assert_eq!(extracted.source, source);
    }

    #[test]
    fn test_extract_keeps_an_incomplete_element() {
        let source = "x = <p>unclosed\n";
        let extracted = extract(source);
        assert!(extracted.templates.is_empty());
        assert_eq!(extracted.source, source);
    }

    #[test]
    fn test_extract_rejects_a_mismatched_closing_tag() {
        let source = "x = <p>hi</q>\n";
        let extracted = extract(source);
        assert!(extracted.templates.is_empty());
    }

    #[test]
    fn test_extract_reads_several_templates() {
        let extracted = extract("a = <p>1</p>\nb = <q>2</q>\n");
        assert_eq!(extracted.templates.len(), 2);
        assert_eq!(
            extracted.source,
            "a = __rune_element_0__(0)\nb = __rune_element_1__(0)\n"
        );
    }

    #[test]
    fn test_extract_positions_are_one_based() {
        let nodes = one("def f():\n    return <p>Hello {x}</p>\n");
        let Node::Element {
            position, children, ..
        } = &nodes[0]
        else {
            panic!("expected an element");
        };
        assert_eq!(*position, Position::new(2, 12));
        assert_eq!(
            children[0],
            Node::Text {
                value: "Hello ".to_string(),
                position: Position::new(2, 15)
            }
        );
        assert_eq!(
            children[1],
            Node::Expression {
                source: "x".to_string(),
                position: Position::new(2, 21)
            }
        );
    }

    #[test]
    fn test_extract_positions_of_a_condition() {
        let source = "def Header(user):\n    return <header>\n        {\n            if user.is_admin:\n                <AdminBadge />\n        }\n    </header>\n";
        let nodes = one(source);
        let Node::Element { children, .. } = &nodes[0] else {
            panic!("expected an element");
        };
        let Node::Condition { position, .. } = &children[0] else {
            panic!("expected a condition");
        };
        assert_eq!(*position, Position::new(3, 9));
    }
}
