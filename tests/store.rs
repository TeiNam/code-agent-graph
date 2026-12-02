use real_graph::store::{int, params, s, text, Busy, Params, Store, LOCK_TIMEOUT};
use std::time::Duration;

#[test]
fn write_then_read_roundtrip() {
    let home = tempfile::tempdir().unwrap();
    let mut w = Store::open_write(home.path(), LOCK_TIMEOUT).unwrap();
    w.run(
        "CREATE (:Probe {name: $n})",
        params([("n", s("it's \"ok\"\n"))]),
    )
    .unwrap();
    w.close().unwrap();
    let mut r = Store::open_read(home.path())
        .unwrap()
        .expect("스토어가 있어야 한다");
    let rows = r
        .run("MATCH (p:Probe) RETURN p.name", Params::new())
        .unwrap();
    assert_eq!(text(&rows[0][0]), "it's \"ok\"\n");
}

#[test]
fn open_read_without_store_is_none() {
    let home = tempfile::tempdir().unwrap();
    assert!(Store::open_read(home.path()).unwrap().is_none());
}

#[test]
fn second_writer_gets_busy_after_timeout() {
    let home = tempfile::tempdir().unwrap();
    let _held = Store::open_write(home.path(), LOCK_TIMEOUT).unwrap();
    let err = Store::open_write(home.path(), Duration::from_millis(500))
        .err()
        .expect("두 번째 쓰기는 실패해야 한다");
    assert!(err.downcast_ref::<Busy>().is_some());
}

#[test]
fn reader_opens_beside_writer() {
    let home = tempfile::tempdir().unwrap();
    Store::open_write(home.path(), LOCK_TIMEOUT)
        .unwrap()
        .close()
        .unwrap();
    let _held = Store::open_write(home.path(), LOCK_TIMEOUT).unwrap();
    assert!(Store::open_read(home.path()).unwrap().is_some());
}

#[test]
fn failed_transaction_rolls_back() {
    let home = tempfile::tempdir().unwrap();
    let mut w = Store::open_write(home.path(), LOCK_TIMEOUT).unwrap();
    let r: anyhow::Result<()> = w.transaction(|st| {
        st.run("CREATE (:Probe {name: 'x'})", Params::new())?;
        anyhow::bail!("중단")
    });
    assert!(r.is_err());
    let rows = w
        .run("MATCH (p:Probe) RETURN count(p)", Params::new())
        .unwrap();
    assert_eq!(int(&rows[0][0]), 0);
}
