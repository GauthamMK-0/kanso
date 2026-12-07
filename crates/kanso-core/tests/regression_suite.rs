use kanso_core::{ACCENT_PALETTE, ApplyReport, CustomizerModule, RgbaColor, accent_by_index};

#[test]
fn rgba_color_all_conversions_and_clamping() {
    let c = RgbaColor::new(0x1A, 0x2B, 0x3C, 0x80);
    assert_eq!(c.to_abgr_u32(), 0x803C_2B1A);
    assert_eq!(c.to_colorref(), 0x003C_2B1A);
    assert_eq!(c.to_rgb_hex_u32(), 0x001A_2B3C);
    assert_eq!(c.to_hex_rgb(), "#1A2B3C");

    let f = c.to_f32_array();
    assert!((f[0] - 0x1A as f32 / 255.0).abs() < 1e-6);
    assert!((f[1] - 0x2B as f32 / 255.0).abs() < 1e-6);
    assert!((f[2] - 0x3C as f32 / 255.0).abs() < 1e-6);
    assert!((f[3] - 0x80 as f32 / 255.0).abs() < 1e-6);

    let opaque = RgbaColor::rgb(10, 20, 30);
    assert_eq!(opaque.a, 255);
    assert_eq!(opaque.with_alpha(-0.5).a, 0);
    assert_eq!(opaque.with_alpha(0.0).a, 0);
    assert_eq!(opaque.with_alpha(0.5).a, 128);
    assert_eq!(opaque.with_alpha(1.0).a, 255);
    assert_eq!(opaque.with_alpha(9.0).a, 255);
}

#[test]
fn accent_palette_integrity_and_clamping() {
    assert_eq!(ACCENT_PALETTE.len(), 6);
    let mut ids = std::collections::HashSet::new();
    for (expected_idx, accent) in ACCENT_PALETTE.iter().enumerate() {
        assert_eq!(accent.index, expected_idx);
        assert!(!accent.id.is_empty());
        assert!(!accent.name.is_empty());
        assert!(ids.insert(accent.id), "duplicate accent id {}", accent.id);
        assert_eq!(accent.tint.a, 255);
        assert_eq!(accent.highlight.a, 255);
        assert!((0.0..360.0).contains(&accent.oklch_hue));
        assert_eq!(accent_by_index(expected_idx), *accent);
    }

    // Out-of-range indices clamp cleanly back to index 0 (Obsidian)
    assert_eq!(accent_by_index(ACCENT_PALETTE.len()), ACCENT_PALETTE[0]);
    assert_eq!(accent_by_index(usize::MAX), ACCENT_PALETTE[0]);
}

struct MockModule {
    enabled: bool,
    last: Option<ApplyReport>,
}

impl CustomizerModule for MockModule {
    fn id(&self) -> &'static str {
        "mock-taskbar"
    }

    fn name(&self) -> &'static str {
        "Mock Taskbar"
    }

    fn description(&self) -> &'static str {
        "Test customizer module contract"
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn apply(&mut self) -> Result<ApplyReport, String> {
        self.enabled = true;
        let report = ApplyReport {
            module_id: self.id(),
            windows_affected: 1,
            simulated: true,
            abgr_color: RgbaColor::rgb(16, 185, 129).to_abgr_u32(),
            summary: "Applied mock module".to_owned(),
        };
        self.last = Some(report.clone());
        Ok(report)
    }

    fn restore_default(&mut self) -> Result<ApplyReport, String> {
        self.enabled = false;
        let report = ApplyReport {
            module_id: self.id(),
            windows_affected: 1,
            simulated: true,
            abgr_color: 0,
            summary: "Restored default".to_owned(),
        };
        self.last = Some(report.clone());
        Ok(report)
    }

    fn last_report(&self) -> Option<&ApplyReport> {
        self.last.as_ref()
    }
}

#[test]
fn customizer_module_lifecycle_contract() {
    let mut module = MockModule {
        enabled: false,
        last: None,
    };
    assert!(!module.is_enabled());
    assert!(module.last_report().is_none());

    let applied = module.apply().expect("apply");
    assert_eq!(applied.module_id, "mock-taskbar");
    assert!(module.is_enabled());
    assert_eq!(module.last_report(), Some(&applied));

    let restored = module.restore_default().expect("restore");
    assert!(!module.is_enabled());
    assert_eq!(module.last_report(), Some(&restored));
}
