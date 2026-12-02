//! 기록·삭제·검색.

use crate::registry::AppRef;
use crate::store::Store;
use anyhow::Result;

/// 조회 결과로 보여 주는 기록.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteView {
    pub id: String,
    pub kind: String,
    pub text: String,
    pub targets: Vec<String>,
    pub created_at: i64,
}

/// 이 앱의 현재 체크아웃에 대상이 없는 기록.
pub fn orphans(_store: &mut Store, _app: &AppRef) -> Result<Vec<NoteView>> {
    Ok(Vec::new())
}

/// 대상과 그 주변(`akeys`)에 붙은 기록.
pub fn notes_around(
    _store: &mut Store,
    _app: &AppRef,
    _target: &crate::impact::Target,
    _akeys: &[String],
) -> Result<Vec<NoteView>> {
    Ok(Vec::new())
}
