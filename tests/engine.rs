use cellforge::Engine;

#[test]
fn set_and_display_by_a1_and_index() {
    let mut e = Engine::new();
    e.set_cell("A1", "2").unwrap();
    e.set_cell("B1", "=A1*10").unwrap();
    assert_eq!(e.get_display(0, 1), "20");
    assert_eq!(e.get_input(0, 1), "=A1*10");
    // editing A1 recomputes A1 and B1
    assert_eq!(e.set_cell_at(0, 0, "5").unwrap(), 2);
    assert_eq!(e.get_display(0, 1), "50");
}

#[test]
fn bad_input_is_reported_and_state_kept() {
    let mut e = Engine::new();
    e.set_cell("A1", "7").unwrap();
    assert!(e.set_cell("A1", "=1+").is_err());
    assert_eq!(e.get_display(0, 0), "7");
    assert!(e.set_cell("not-an-addr", "1").is_err());
    assert!(e.set_cell_at(1_048_576, 0, "1").is_err());
    assert!(e.set_cell_at(0, 16_384, "1").is_err());
    assert_eq!(e.cell_count(), 1);
}

#[test]
fn viewport_is_row_major_and_clamped() {
    let mut e = Engine::new();
    e.set_cell("A1", "1").unwrap();
    e.set_cell("B1", "text").unwrap();
    e.set_cell("A2", "=A1+1").unwrap();
    e.set_cell("B2", "=B2").unwrap();
    assert_eq!(e.viewport(0, 0, 2, 2), ["1", "text", "2", "#CYCLE!"]);
    // far outside the data, and past the grid edge, never panics
    assert_eq!(e.viewport(1_048_575, 16_383, 2, 2), ["", "", "", ""]);
    assert_eq!(e.viewport(u32::MAX, u32::MAX, 2, 2), ["", "", "", ""]);
    assert!(e.viewport(0, 0, 0, 5).is_empty());
}

#[test]
fn deep_row_in_100k_grid() {
    let mut e = Engine::new();
    e.set_cell("A100000", "3").unwrap();
    e.set_cell("B1", "=A100000*2").unwrap();
    assert_eq!(e.get_display(0, 1), "6");
    assert_eq!(Engine::col_name(27), "AB");
}
