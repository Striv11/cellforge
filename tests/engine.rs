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

#[test]
fn lookup_formulas_recalculate_when_table_changes() {
    let mut e = Engine::new();
    for (a, v) in [("A1", "apple"), ("B1", "3"), ("A2", "pear"), ("B2", "4")] {
        e.set_cell(a, v).unwrap();
    }
    e.set_cell("D1", "=VLOOKUP(\"pear\",A1:B2,2,FALSE)")
        .unwrap();
    e.set_cell("D2", "=IFERROR(VLOOKUP(\"fig\",A1:B2,2,FALSE),\"none\")")
        .unwrap();
    e.set_cell("D3", "=SUMIF(B1:B2,\">3\")").unwrap();
    assert_eq!(e.get_display(0, 3), "4");
    assert_eq!(e.get_display(1, 3), "none");
    assert_eq!(e.get_display(2, 3), "4");
    e.set_cell("A2", "fig").unwrap();
    e.set_cell("B2", "9").unwrap();
    assert_eq!(e.get_display(0, 3), "#N/A");
    assert_eq!(e.get_display(1, 3), "9");
    assert_eq!(e.get_display(2, 3), "9");
}

#[test]
fn undo_redo_restores_values_and_recalculates() {
    let mut e = Engine::new();
    e.set_cell("A1", "2").unwrap();
    e.set_cell("B1", "=A1*10").unwrap();
    e.set_cell("A1", "5").unwrap();
    assert_eq!(e.get_display(0, 1), "50");
    assert!(e.undo());
    assert_eq!(
        (e.get_display(0, 0), e.get_display(0, 1)),
        ("2".into(), "20".into())
    );
    assert!(e.undo());
    assert_eq!(e.get_display(0, 1), "");
    assert!(e.redo());
    assert_eq!(e.get_display(0, 1), "20"); // B1 formula restored over A1 = 2
}

#[test]
fn new_edit_clears_redo_and_failed_edit_is_not_recorded() {
    let mut e = Engine::new();
    e.set_cell("A1", "1").unwrap();
    e.set_cell("A1", "2").unwrap();
    assert!(e.undo());
    assert!(e.can_redo());
    assert!(e.set_cell("A1", "=1+").is_err());
    assert!(e.can_redo(), "failed edit must not clear redo");
    e.set_cell("A1", "9").unwrap();
    assert!(!e.can_redo());
    assert!(e.undo());
    assert_eq!(e.get_display(0, 0), "1");
    assert!(e.undo());
    assert!(!e.undo());
    assert_eq!(e.cell_count(), 0);
}

#[test]
fn csv_round_trip_keeps_formulas_and_quoting() {
    let mut e = Engine::new();
    e.set_cell("A1", "name, with comma").unwrap();
    e.set_cell("B1", "say \"hi\"").unwrap();
    e.set_cell("A3", "4").unwrap();
    e.set_cell("B3", "=A3*2").unwrap();
    let csv = e.export_csv();
    assert_eq!(csv, "\"name, with comma\",\"say \"\"hi\"\"\"\n,\n4,=A3*2\n");
    let mut f = Engine::new();
    assert_eq!(f.import_csv(0, 0, &csv).unwrap(), 4);
    assert_eq!(f.export_csv(), csv);
    assert_eq!(f.get_display(2, 1), "8");
}

#[test]
fn csv_import_is_one_undo_step_and_atomic_on_error() {
    let mut e = Engine::new();
    e.set_cell("A1", "keep").unwrap();
    assert_eq!(e.import_csv(1, 1, "1,2\r\n3,=A2+B2").unwrap(), 4);
    assert_eq!(e.get_display(2, 2), "1"); // C3 = A2 (empty) + B2 (1)
    assert!(e.undo());
    assert_eq!(e.cell_count(), 1);
    assert!(e.redo());
    assert_eq!(e.cell_count(), 5);
    // bad formula in the middle: nothing changes
    let before = e.export_csv();
    assert!(e.import_csv(10, 0, "7,8\n=1+,9").is_err());
    assert_eq!(e.export_csv(), before);
    assert!(e.import_csv(1_048_575, 0, "1\n2").is_err());
    assert_eq!(e.export_csv(), before);
    assert_eq!(Engine::new().export_csv(), "");
}

#[test]
fn copy_shifts_relative_references_and_undoes() {
    let mut e = Engine::new();
    e.set_cell("A1", "2").unwrap();
    e.set_cell("A2", "3").unwrap();
    e.set_cell("B1", "=A1*$A$1").unwrap();
    // Copy B1 down one row: =A2*$A$1
    assert_eq!(e.copy_range(0, 1, 1, 1, 1, 1, false).unwrap(), 1);
    assert_eq!(e.get_input(1, 1), "=A2*$A$1");
    assert_eq!(e.get_display(1, 1), "6");
    // Editing the source of the pasted formula recalculates it.
    e.set_cell("A2", "10").unwrap();
    assert_eq!(e.get_display(1, 1), "20");
    e.undo();
    assert_eq!(e.get_display(1, 1), "6");
    e.undo();
    assert_eq!(e.get_input(1, 1), "");
}

#[test]
fn copy_is_atomic_and_cut_moves() {
    let mut e = Engine::new();
    e.set_cell("A1", "1").unwrap();
    e.set_cell("B1", "=A1").unwrap();
    // Moving B1's =A1 one column left would leave the grid: nothing changes.
    let before = e.export_csv();
    assert!(e.copy_range(0, 1, 1, 1, 0, 0, false).is_err());
    assert_eq!(e.export_csv(), before);
    // Overlapping copy reads the original inputs; cut clears the vacated cell.
    let mut e = Engine::new();
    e.set_cell("A1", "5").unwrap();
    e.set_cell("B1", "=A1+1").unwrap();
    e.copy_range(0, 0, 1, 2, 3, 0, true).unwrap();
    assert_eq!(e.get_input(0, 0), "");
    assert_eq!(e.get_input(0, 1), "");
    assert_eq!(e.get_input(3, 1), "=A4+1");
    assert_eq!(e.get_display(3, 1), "6");
    assert!(e.copy_range(0, 0, 2, 2, 1048575, 0, false).is_err());
}
