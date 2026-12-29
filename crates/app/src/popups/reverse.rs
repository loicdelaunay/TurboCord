//! Looking for a picture on the web: the service gets its address, in the browser.

use crate::{
    chat::Medium,
    i18n::{Translate, media as t},
    interface, net,
    overlay::{self, Confirm},
    shared::{AppExt, on_network},
};
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use turbocord_core::Key;
use turbocord_ui::media::Source;
use url::Url;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Service {
    Google,
    Bing,
    Yandex,
    TinEye,
}

impl Service {
    const ALL: [Self; 4] = [Self::Google, Self::Bing, Self::Yandex, Self::TinEye];

    /// The last one chosen first.
    pub fn all(cx: &App) -> [Self; 4] {
        let mut all = Self::ALL;
        if let Some(last) = interface::read(cx.core()).picture_search {
            all.sort_by_key(|s| *s != last);
        }
        all
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Google => "Google Lens",
            Self::Bing => "Bing",
            Self::Yandex => "Yandex",
            Self::TinEye => "TinEye",
        }
    }

    fn search(self, picture: &Url) -> Url {
        let (page, name, before) = match self {
            Self::Google => ("https://lens.google.com/uploadbyurl", "url", ""),
            Self::Bing => ("https://www.bing.com/images/search?view=detailv2&iss=sbi", "q", "imgurl:"),
            Self::Yandex => ("https://yandex.com/images/search?rpt=imageview", "url", ""),
            Self::TinEye => ("https://tineye.com/search", "url", ""),
        };
        let mut url = Url::parse(page).expect("a known address");
        url.query_pairs_mut().append_pair(name, &format!("{before}{picture}"));
        url
    }
}

/// The address to give to a service, if it can reach it and this feature is on.
pub fn address(medium: &Medium, cx: &App) -> Option<Url> {
    if medium.item.video || !cx.core().read(|s| s.settings.features.reverse_search) {
        return None;
    }
    let Source::Url(url) = &medium.sharp else { return None };
    Url::parse(url).ok().filter(net::looks_public)
}

/// `channel` is where the picture was sent: a private conversation asks first, once.
pub fn search(service: Service, picture: Url, channel: Option<Key>, window: &mut Window, cx: &mut App) {
    interface::update(cx, |i| i.picture_search = Some(service));
    let private = channel.is_some_and(|c| cx.core().read(|s| s.channel(c).is_none_or(|c| c.kind.is_dm())));
    if !private || interface::read(cx.core()).private_search_told {
        return go(service, picture, cx);
    }
    let question = Confirm {
        title: cx.t(t::PRIVATE_SEARCH),
        text: t::private_search_text(cx.lang(), service.name()).into(),
        action: cx.t(t::SEARCH_ANYWAY),
        danger: false,
    };
    overlay::confirm(question, window, cx, move |_, cx| {
        interface::update(cx, |i| i.private_search_told = true);
        go(service, picture.clone(), cx);
    });
}

fn go(service: Service, picture: Url, cx: &mut App) {
    let url = service.search(&picture);
    // The name of a public server may still be one of this network.
    let reachable = on_network(cx, async move { net::is_reachable(&picture).await });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let reachable = reachable.await.unwrap_or(false);
        cx.update(|cx| {
            if reachable {
                turbocord_ui::open_link(url.as_str(), cx);
            } else {
                overlay::toast(cx.t(t::NOT_PUBLIC), cx);
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::{Service, Url};

    #[test]
    fn the_whole_address_reaches_the_service() {
        let picture = Url::parse("https://cdn.example.org/a%20b.png?ex=1&hm=2#c").unwrap();
        let asked = |service: Service| {
            let url = service.search(&picture);
            let last = url.query_pairs().last().unwrap();
            (url.host_str().unwrap().to_owned(), last.0.into_owned(), last.1.into_owned())
        };
        let given = picture.to_string();
        assert_eq!(asked(Service::Google), ("lens.google.com".into(), "url".into(), given.clone()));
        assert_eq!(asked(Service::Bing), ("www.bing.com".into(), "q".into(), format!("imgurl:{given}")));
        assert_eq!(asked(Service::Yandex), ("yandex.com".into(), "url".into(), given.clone()));
        assert_eq!(asked(Service::TinEye), ("tineye.com".into(), "url".into(), given));
    }
}
