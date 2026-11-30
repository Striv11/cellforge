use cellforge::{eval, parse, CellAddr, Context, Value};

struct Empty;
impl Context for Empty {
    fn cell(&self, _: CellAddr) -> Value {
        Value::Empty
    }
}

#[test]
fn readme_example() {
    assert_eq!(
        eval(&parse("ROUND(2*(3+4)^2/7, 1)").unwrap(), &Empty),
        Value::Number(14.0)
    );
}
