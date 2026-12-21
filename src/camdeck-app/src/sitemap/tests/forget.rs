//! "Forget learned paths": the reducer counts each request, and only a preview build takes it.

use super::*;

fn forgets(st: &mut AppState) -> Vec<Effect> {
    crate::state::update(st, Msg::Sitemap(SitemapMsg::ForgetLearned))
}

#[test]
fn each_request_bumps_the_forget_counter() {
    let mut st = state_with(2);
    st.preview = true;
    assert_eq!(st.sitemap.forget_learned, 0);
    forgets(&mut st);
    assert_eq!(st.sitemap.forget_learned, 1);
    forgets(&mut st);
    assert_eq!(st.sitemap.forget_learned, 2);
}

#[test]
fn without_preview_the_request_is_dropped() {
    let mut st = state_with(2);
    st.preview = false;
    assert!(forgets(&mut st).is_empty());
    assert_eq!(st.sitemap.forget_learned, 0);
}
