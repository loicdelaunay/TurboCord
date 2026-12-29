use crate::Rgb;

/// The accent colour chosen in the system's settings, or `None` when there is
/// none: use the theme's seed then.
///
/// Read on demand and blocking, for up to two seconds if the Linux portal does
/// not answer: call it off the UI thread.
pub fn system_accent() -> Option<Rgb> {
    platform::accent()
}

#[cfg(target_os = "linux")]
mod platform {
    use super::Rgb;
    use std::time::Duration;
    use zbus::connection::Builder;
    use zbus::{Connection, OwnedVariant, Structure, Variant};

    pub fn accent() -> Option<Rgb> {
        let read = async {
            let connection = Builder::session().method_timeout(Duration::from_secs(2)).build().await.ok()?;
            portal(&connection).await
        };
        // On a thread of its own because blocking on zbus panics inside of an
        // asynchronous task, where the caller may well be.
        std::thread::spawn(|| zbus::block_on(read)).join().ok()?
    }

    pub(super) async fn portal(connection: &Connection) -> Option<Rgb> {
        // `ReadOne` came with version 2 of the interface; `Read` is the old one.
        for method in ["ReadOne", "Read"] {
            let reply = connection
                .call_method(
                    Some("org.freedesktop.portal.Desktop"),
                    "/org/freedesktop/portal/desktop",
                    Some("org.freedesktop.portal.Settings"),
                    method,
                    &("org.freedesktop.appearance", "accent-color"),
                )
                .await;
            if let Ok(reply) = reply {
                return rgb(reply.body().deserialize::<OwnedVariant>().ok()?.into());
            }
        }
        None
    }

    fn rgb(mut value: Variant<'_>) -> Option<Rgb> {
        // `Read` wraps its answer in a second variant.
        while let Variant::Variant(inner) = value {
            value = *inner;
        }
        let (r, g, b): (f64, f64, f64) = Structure::try_from(value).ok()?.try_into().ok()?;
        // The portal says "no accent" with values outside of [0, 1].
        let channel = |c: f64| (0.0..=1.0).contains(&c).then(|| (c * 255.0).round() as u8);
        Some(Rgb(channel(r)?, channel(g)?, channel(b)?))
    }
}

#[cfg(windows)]
mod platform {
    use super::Rgb;

    pub fn accent() -> Option<Rgb> {
        let dwm = windows_registry::CURRENT_USER.open(r"Software\Microsoft\Windows\DWM").ok()?;
        super::from_abgr(dwm.get_u32("AccentColor").ok()?)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::Rgb;

    pub fn accent() -> Option<Rgb> {
        super::from_defaults(read("AppleAccentColor").as_deref(), read("AppleHighlightColor").as_deref())
    }

    fn read(key: &str) -> Option<String> {
        let output = std::process::Command::new("/usr/bin/defaults").args(["read", "-g", key]).output().ok()?;
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
mod platform {
    pub fn accent() -> Option<super::Rgb> {
        None
    }
}

/// Windows stores `0xAABBGGRR`.
#[cfg(any(windows, test))]
fn from_abgr(value: u32) -> Option<Rgb> {
    let [r, g, b, _] = value.to_le_bytes();
    Some(Rgb(r, g, b))
}

/// macOS stores the accent as an index and the highlight as `0.7 0.8 1.0 Blue`.
/// Without an index the accent is "multicolour": each app uses its own.
#[cfg(any(target_os = "macos", test))]
fn from_defaults(accent: Option<&str>, highlight: Option<&str>) -> Option<Rgb> {
    Some(Rgb::from_u32(match accent.and_then(|index| index.parse::<i32>().ok()) {
        Some(-1) => 0x8C8C8C,
        Some(0) => 0xFF5257,
        Some(1) => 0xF7821B,
        Some(2) => 0xFFC600,
        Some(3) => 0x62BA46,
        Some(4) => 0x007AFF,
        Some(5) => 0xA550A7,
        Some(6) => 0xF74F9E,
        _ => {
            let mut channels = highlight?
                .split_whitespace()
                .map(|c| c.parse::<f32>().ok().filter(|c| (0.0..=1.0).contains(c)).map(|c| (c * 255.0).round() as u8));
            let mut next = || channels.next().flatten();
            return Some(Rgb(next()?, next()?, next()?));
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_channels_are_reversed() {
        assert_eq!(from_abgr(0xff_d4_78_00), Some(Rgb(0x00, 0x78, 0xd4)));
    }

    #[test]
    fn macos_accent_then_highlight_then_nothing() {
        assert_eq!(from_defaults(Some("5"), None), Some(Rgb(0xa5, 0x50, 0xa7)));
        assert_eq!(from_defaults(None, Some("1.000000 0.0 0.2 Pink")), Some(Rgb(255, 0, 51)));
        assert_eq!(from_defaults(None, None), None);
        assert_eq!(from_defaults(Some("x"), Some("1 2 Other")), None);
    }

    #[cfg(target_os = "linux")]
    mod portal {
        use super::super::platform::portal;
        use crate::Rgb;
        use std::os::unix::net::UnixStream;
        use zbus::connection::Builder;
        use zbus::{OwnedVariant, Variant};

        struct Settings {
            modern: bool,
            color: (f64, f64, f64),
        }

        #[zbus::interface(name = "org.freedesktop.portal.Settings")]
        impl Settings {
            fn read_one(&self, namespace: &str, key: &str) -> zbus::fdo::Result<OwnedVariant> {
                assert_eq!((namespace, key), ("org.freedesktop.appearance", "accent-color"));
                if !self.modern {
                    return Err(zbus::fdo::Error::UnknownMethod("ReadOne".into()));
                }
                Ok(Variant::from(self.color).try_into().unwrap())
            }

            fn read(&self, _namespace: &str, _key: &str) -> OwnedVariant {
                Variant::Variant(Box::new(Variant::from(self.color))).try_into().unwrap()
            }
        }

        fn accent(modern: bool, color: (f64, f64, f64)) -> Option<Rgb> {
            let (server, client) = UnixStream::pair().unwrap();
            let guid = zbus::Guid::from_static_str("0123456789abcdef0123456789abcdef").unwrap();
            zbus::block_on(async {
                let server = Builder::unix_stream(server)
                    .server(guid)
                    .p2p()
                    .serve_at("/org/freedesktop/portal/desktop", Settings { modern, color })
                    .build();
                let client = Builder::unix_stream(client).p2p().build();
                let (_server, client) = futures::try_join!(server, client).unwrap();
                portal(&client).await
            })
        }

        #[test]
        fn reads_both_versions_of_the_interface() {
            for modern in [true, false] {
                assert_eq!(accent(modern, (0.2, 0.4, 1.0)), Some(Rgb(51, 102, 255)));
            }
        }

        #[test]
        fn out_of_range_means_no_accent() {
            assert_eq!(accent(true, (-1.0, -1.0, -1.0)), None);
        }
    }
}
