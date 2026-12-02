//! tree-sitter 공용 도우미.

use crate::model::{Problem, ProblemKind};
use std::path::Path;
use tree_sitter::{Language, Node, Parser, Tree};

pub fn parse(language: &Language, source: &str) -> Option<Tree> {
    let mut parser = Parser::new();
    parser.set_language(language).ok()?;
    parser.parse(source, None)
}

pub fn text<'a>(node: Node, source: &'a str) -> &'a str {
    node.utf8_text(source.as_bytes()).unwrap_or("")
}

/// 1부터 세는 시작 줄.
pub fn line(node: Node) -> u32 {
    node.start_position().row as u32 + 1
}

pub fn children<'t>(node: Node<'t>) -> Vec<Node<'t>> {
    let mut cursor = node.walk();
    node.children(&mut cursor).collect()
}

pub fn named_children<'t>(node: Node<'t>) -> Vec<Node<'t>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

fn failure(file: &str, what: &str) -> Problem {
    Problem {
        kind: ProblemKind::ParseFailure,
        file: file.to_string(),
        line: 1,
        what: what.to_string(),
    }
}

/// 파일을 읽어 파싱한다. 읽지 못하면 `Err`, 문법 오류가 있으면 트리와 함께 `Problem` 을 준다.
pub fn load(
    root: &Path,
    file: &str,
    language: &Language,
) -> Result<(String, Tree, Option<Problem>), Problem> {
    let bytes = std::fs::read(root.join(file))
        .map_err(|error| failure(file, &format!("읽을 수 없음: {error}")))?;
    let source = String::from_utf8(bytes).map_err(|_| failure(file, "UTF-8 이 아님"))?;
    let tree = parse(language, &source).ok_or_else(|| failure(file, "파싱 실패"))?;
    let problem = tree
        .root_node()
        .has_error()
        .then(|| failure(file, "문법 오류"));
    Ok((source, tree, problem))
}
