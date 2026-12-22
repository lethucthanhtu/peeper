//! "Forget learned paths": the reducer counts each request, in every build.

use super::*;

#[test]
fn each_request_bumps_the_forget_counter() {
    for preview in [false, true] {
        let mut st = state_with(2);
        st.preview = preview;
        for count in 1..=2 {
            crate::state::update(&mut st, Msg::Sitemap(SitemapMsg::ForgetLearned));
            assert_eq!(st.sitemap.forget_learned, count, "preview={preview}");
        }
    }
}
