//! Shared statement-tree walks used by GP (and similar AST consumers).

use crate::types::{ExecutableProgram, ExecutableStatement, ExecutableStatementKind};

pub(crate) fn count_statements(statements: &[ExecutableStatement]) -> usize {
    statements.iter().map(count_statement).sum()
}

/// Count statements in main and every function body (BTreeMap name order does not matter).
pub(crate) fn count_program_statements(program: &ExecutableProgram) -> usize {
    let main = count_statements(&program.statements);
    let functions = program
        .functions
        .values()
        .map(|function| count_statements(&function.body))
        .sum::<usize>();
    main + functions
}

pub(crate) fn count_statement(statement: &ExecutableStatement) -> usize {
    1 + match &statement.kind {
        ExecutableStatementKind::Sequence(statements) => count_statements(statements),
        ExecutableStatementKind::If {
            true_body,
            false_body,
            ..
        } => {
            count_statement(true_body)
                + false_body
                    .as_ref()
                    .map(|body| count_statement(body))
                    .unwrap_or(0)
        }
        ExecutableStatementKind::While { body, .. } => {
            body.as_ref().map(|body| count_statement(body)).unwrap_or(0)
        }
        _ => 0,
    }
}

/// Pre-order index of the statement at `index`, calling `f` with a mutable reference.
pub(crate) fn with_statement_at_mut<R>(
    statements: &mut [ExecutableStatement],
    index: usize,
    f: &mut impl FnMut(&mut ExecutableStatement) -> R,
) -> Option<R> {
    let mut remaining = index;
    for statement in statements.iter_mut() {
        if remaining == 0 {
            return Some(f(statement));
        }
        remaining -= 1;
        if let Some(result) = with_nested_mut(statement, &mut remaining, f) {
            return Some(result);
        }
    }
    None
}

/// Pre-order index across main statements, then each function body in name order.
pub(crate) fn with_program_statement_at_mut<R>(
    program: &mut ExecutableProgram,
    index: usize,
    mut f: impl FnMut(&mut ExecutableStatement) -> R,
) -> Option<R> {
    let main_count = count_statements(&program.statements);
    if index < main_count {
        return with_statement_at_mut(&mut program.statements, index, &mut f);
    }
    let mut remaining = index - main_count;
    for function in program.functions.values_mut() {
        let body_count = count_statements(&function.body);
        if remaining < body_count {
            return with_statement_at_mut(&mut function.body, remaining, &mut f);
        }
        remaining -= body_count;
    }
    None
}

pub(crate) fn take_program_statement_at(
    program: &mut ExecutableProgram,
    index: usize,
) -> Option<ExecutableStatement> {
    with_program_statement_at_mut(program, index, |statement| statement.clone())
}

pub(crate) fn set_program_statement_at(
    program: &mut ExecutableProgram,
    index: usize,
    replacement: ExecutableStatement,
) -> Option<()> {
    with_program_statement_at_mut(program, index, |statement| {
        *statement = replacement.clone();
    })
}

fn with_nested_mut<R>(
    statement: &mut ExecutableStatement,
    remaining: &mut usize,
    f: &mut impl FnMut(&mut ExecutableStatement) -> R,
) -> Option<R> {
    match &mut statement.kind {
        ExecutableStatementKind::Sequence(statements) => {
            for child in statements.iter_mut() {
                if *remaining == 0 {
                    return Some(f(child));
                }
                *remaining -= 1;
                if let Some(result) = with_nested_mut(child, remaining, f) {
                    return Some(result);
                }
            }
            None
        }
        ExecutableStatementKind::If {
            true_body,
            false_body,
            ..
        } => {
            if *remaining == 0 {
                return Some(f(true_body));
            }
            *remaining -= 1;
            if let Some(result) = with_nested_mut(true_body, remaining, f) {
                return Some(result);
            }
            if let Some(false_body) = false_body {
                if *remaining == 0 {
                    return Some(f(false_body));
                }
                *remaining -= 1;
                with_nested_mut(false_body, remaining, f)
            } else {
                None
            }
        }
        ExecutableStatementKind::While { body, .. } => {
            let Some(body) = body else {
                return None;
            };
            if *remaining == 0 {
                return Some(f(body));
            }
            *remaining -= 1;
            with_nested_mut(body, remaining, f)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::count_program_statements;
    use crate::compile_executable_source;

    #[test]
    fn count_program_statements_includes_function_bodies() {
        let main_only = compile_executable_source("move(1);").expect("compile main");
        let with_function =
            compile_executable_source("fn int f() { return 1; } move(f());").expect("compile fn");
        assert_eq!(count_program_statements(&main_only), 1);
        assert!(
            count_program_statements(&with_function) > count_program_statements(&main_only),
            "function body statements must be visited"
        );
    }

    #[test]
    fn statement_index_reaches_nested_sequence_if_else_and_while() {
        use super::{set_program_statement_at, take_program_statement_at};
        use crate::types::{ExecutableAction, ExecutableStatementKind};

        let source = "\
{ { mine(); } }
if (true) { { dump(); } } else { rotate(90); }
while (false) { { move(1); } }
while (mine());
move(2);
fn int buried() { dumpA(); }
";
        let program = compile_executable_source(source).expect("nested program compiles");
        let count = count_program_statements(&program);
        assert!(
            count > 6,
            "expected nested statements to be indexed, got {count}"
        );

        let mut seen_mine = false;
        let mut seen_dump = false;
        let mut seen_rotate = false;
        let mut seen_move = false;
        let mut seen_after_empty_while = false;
        let mut seen_dump_a = false;
        for index in 0..count {
            let mut cursor = program.clone();
            let statement = take_program_statement_at(&mut cursor, index)
                .unwrap_or_else(|| panic!("index {index} of {count} should exist"));
            match &statement.kind {
                ExecutableStatementKind::Action(ExecutableAction::Mine) => seen_mine = true,
                ExecutableStatementKind::Action(ExecutableAction::Dump(0)) => seen_dump = true,
                ExecutableStatementKind::Action(ExecutableAction::Dump(1)) => seen_dump_a = true,
                ExecutableStatementKind::Action(ExecutableAction::Rotate(angle)) => {
                    assert!((*angle - 90.0).abs() < f64::EPSILON);
                    seen_rotate = true;
                }
                ExecutableStatementKind::Action(ExecutableAction::Move(distance)) => {
                    if (*distance - 1.0).abs() < f64::EPSILON {
                        seen_move = true;
                    } else if (*distance - 2.0).abs() < f64::EPSILON {
                        seen_after_empty_while = true;
                    }
                }
                _ => {}
            }
        }
        assert!(seen_mine, "nested sequence mine was not indexed");
        assert!(seen_dump, "if-body dump was not indexed");
        assert!(seen_rotate, "else rotate was not indexed");
        assert!(seen_move, "while-body move was not indexed");
        assert!(
            seen_after_empty_while,
            "statement after an empty while was not indexed"
        );
        assert!(seen_dump_a, "function-body dumpA was not indexed");

        let mut replaced = program.clone();
        let rotate = {
            let mut rotate_program = compile_executable_source("rotate(45);").expect("rotate");
            take_program_statement_at(&mut rotate_program, 0).expect("rotate statement")
        };
        let mine_index = (0..count)
            .find(|&index| {
                let mut cursor = program.clone();
                matches!(
                    take_program_statement_at(&mut cursor, index).map(|statement| statement.kind),
                    Some(ExecutableStatementKind::Action(ExecutableAction::Mine))
                )
            })
            .expect("mine index");
        set_program_statement_at(&mut replaced, mine_index, rotate).expect("replace mine");
        let mut after = replaced.clone();
        let now = take_program_statement_at(&mut after, mine_index).expect("replaced slot");
        assert!(
            matches!(
                &now.kind,
                ExecutableStatementKind::Action(ExecutableAction::Rotate(angle))
                    if (*angle - 45.0).abs() < f64::EPSILON
            ),
            "replacing a nested statement should change only that index"
        );
    }

    #[test]
    fn empty_while_body_is_not_a_selectable_statement() {
        use super::take_program_statement_at;
        use crate::types::{ExecutableAction, ExecutableStatementKind};

        let mut program =
            compile_executable_source("while (mine()); mine();").expect("empty while compiles");
        let count = count_program_statements(&program);
        assert_eq!(count, 2, "empty while body must not add a statement");
        let second = take_program_statement_at(&mut program, 1).expect("following mine");
        assert!(
            matches!(
                second.kind,
                ExecutableStatementKind::Action(ExecutableAction::Mine)
            ),
            "the statement after an empty while is the next index"
        );
        assert!(take_program_statement_at(&mut program, 2).is_none());
    }
}
