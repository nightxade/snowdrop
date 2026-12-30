//! Web CSS becomes GTK CSS, and what cannot is said rather than dropped.

mod common;

use common::cases;
use snowdrop_theme::engine::{Appearance, ReducedMotion, Shell};
use snowdrop_theme::gtk_css::{self, Origin, Problem, Translation};
use snowdrop_theme::tokens::Token;

fn translate(css: &str) -> Translation {
    gtk_css::translate(css, Origin::Custom, 1.0)
}

fn everything(out: &Translation) -> String {
    format!("{}{}", out.elements, out.css)
}

/// The output on one line, when nothing was left out.
fn clean(css: &str) -> String {
    let out = translate(css);
    assert_eq!(out.problems, [], "{css}");
    everything(&out)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn selector(web: &str) -> String {
    let out = clean(&format!("{web} {{ color: red }}"));
    out.strip_suffix(" { color: red; }")
        .unwrap_or_else(|| panic!("{out}"))
        .to_owned()
}

/// The web has the first shadow on top, GTK the last.
#[test]
fn shadows_lie_on_each_other_as_on_the_web() {
    assert_eq!(
        clean(".a { box-shadow: 0 0 0 2px rgba(0, 0, 0, 0.5), inset 0 0 1px red, 0 0 0 4px blue }"),
        ".a { box-shadow: 0 0 0 4px blue, inset 0 0 1px red, 0 0 0 2px rgba(0, 0, 0, 0.5); }"
    );
    assert_eq!(
        clean(".a { text-shadow: 0 0 red, 0 0 blue; color: red }"),
        ".a { text-shadow: 0 0 blue, 0 0 red; color: red; }"
    );
    // What is written with a variable is turned round in both places.
    assert_eq!(
        clean(":root { --snowdrop-shadow-menu: 0 0 red, 0 0 blue }"),
        ":root { --snowdrop-shadow-menu: 0 0 blue, 0 0 red; }"
    );
    assert_eq!(
        clean(".a { box-shadow: var(--snowdrop-shadow-menu), 0 0 green }"),
        ".a { box-shadow: 0 0 green, var(--snowdrop-shadow-menu); }"
    );
}

/// The web takes them for none; GTK draws the corners inside out.
#[test]
fn corners_are_never_less_than_none() {
    assert_eq!(
        clean(".a { border-radius: calc(var(--snowdrop-radius-sm) - 3px) 2px }"),
        ".a { border-radius: max(0px, calc(var(--snowdrop-radius-sm) - 3px)) 2px; }"
    );
    assert_eq!(
        clean(".a { border-start-start-radius: calc(1px - 2px) }"),
        ".a { border-top-left-radius: max(0px, calc(1px - 2px)); }"
    );
    assert_eq!(
        clean(".a { border-radius: 4px 50% }"),
        ".a { border-radius: 4px 50%; }"
    );
}

#[test]
fn rules_for_elements_stay_off_the_title_bar() {
    let out = translate("* { opacity: 0 } button, .a button, headerbar { color: red }");
    assert_eq!(
        out.elements,
        ".sd-app * {\n  opacity: 0;\n}\n.sd-app button {\n  color: red;\n}\n"
    );
    assert_eq!(out.css, ".a button, headerbar {\n  color: red;\n}\n");
}

#[test]
fn attributes_become_classes_however_they_are_quoted() {
    for web in [
        "[data-snowdrop='message']",
        "[data-snowdrop=\"message\"]",
        "[data-snowdrop=message]",
        "[ data-snowdrop = 'message' ]",
        "[data-\\73nowdrop='mess\\61ge']",
    ] {
        assert_eq!(selector(web), ".sd-message", "{web}");
    }
    assert_eq!(selector("[data-mention]"), ".data-mention");
    assert_eq!(selector("[data-status='read']"), ".data-status-read");
    assert_eq!(
        selector("[data-snowdrop='message'][data-mention]"),
        ".sd-message.data-mention"
    );
    assert_eq!(
        selector("[data-slot='message.decorations']"),
        ".data-slot-message\\.decorations"
    );
}

#[test]
fn the_bundled_fonts_go_by_the_names_in_their_files() {
    assert_eq!(
        clean(".x { font-family: 'Inter Variable', \"JetBrains Mono Variable\", 'Inter V' }"),
        ".x { font-family: \"Inter\", \"JetBrains Mono\", \"Inter V\"; }"
    );
}

#[test]
fn a_line_is_as_high_as_the_web_makes_it() {
    let height = |value: &str| {
        let out = clean(&format!(".x {{ line-height: {value} }}"));
        out.strip_prefix(".x { --line-height: ")
            .and_then(|rest| rest.strip_suffix("; }"))
            .unwrap_or_else(|| panic!("{out}"))
            .to_owned()
    };
    assert_eq!(height("1.45"), "calc(1.45 * 1em)");
    assert_eq!(height("0"), "calc(0 * 1em)");
    assert_eq!(
        height("var(--snowdrop-line-height-ui)"),
        "calc(var(--snowdrop-line-height-ui) * 1em)"
    );
    for same in ["20px", "130%", "1.2em", "normal", "inherit"] {
        assert_eq!(height(same), same);
    }
    let sheet = gtk_css::stylesheet(&Appearance::default(), "", false).css;
    assert!(sheet.contains(":root * {\n  line-height: var(--line-height, normal);"));
}

#[test]
fn only_the_widget_with_the_focus_is_focus_visible() {
    assert_eq!(selector(":focus-visible"), ":focus:focus-visible");
    assert_eq!(
        selector(".tile:not(:focus-visible)"),
        ".tile:not(:focus), .tile:not(:focus-visible)"
    );
}

#[test]
fn the_document_is_the_window() {
    assert_eq!(selector(":root"), ":root");
    assert_eq!(selector("html body"), ":root");
    assert_eq!(
        selector("html[data-shell='tui'] body [data-snowdrop=rail]"),
        ":root.data-shell-tui .sd-rail"
    );
    assert_eq!(
        selector("[data-theme-kind=dark] > button"),
        ".data-theme-kind-dark > button"
    );
}

#[test]
fn lists_combinators_and_states_are_kept() {
    assert_eq!(selector(".a > .b + .c ~ .d .e"), ".a > .b + .c ~ .d .e");
    assert_eq!(
        selector("button:hover, textarea:focus"),
        "button:hover, textview:focus"
    );
    assert_eq!(selector("input:enabled"), "entry:not(:disabled)");
    assert_eq!(selector("entry::selection"), ".sd-app entry selection");
}

#[test]
fn what_needs_an_or_is_written_out() {
    assert_eq!(selector(":is(.a, .b) .c"), ".a .c, .b .c");
    assert_eq!(selector("button:where(.a, .b)"), "button.a, button.b");
    assert_eq!(selector(".x:not(.a, .b)"), ".x:not(.a):not(.b)");
    assert_eq!(selector(".x:not(.a.b)"), ".x:not(.a), .x:not(.b)");
    assert_eq!(
        selector("[data-snowdrop=message]:not([data-compact])"),
        ".sd-message:not(.data-compact)"
    );
}

#[test]
fn nested_rules_are_written_out() {
    assert_eq!(
        clean(".a { color: red; &:hover { color: blue } & > .b { color: red } .c { color: red } }"),
        ".a { color: red; } .a:hover { color: blue; } .a > .b { color: red; } .a .c { color: red; }"
    );
}

#[test]
fn logical_properties_and_gaps_are_renamed() {
    assert_eq!(
        clean(".x { padding-block: 4px; margin-inline: 1px 2px; gap: 3px 5px }"),
        ".x { padding-top: 4px; padding-bottom: 4px; margin-left: 1px; margin-right: 2px; \
         border-spacing: 5px 3px; }"
    );
    assert_eq!(
        clean(".x { border-inline-start: 2px solid red; min-block-size: 1em }"),
        ".x { border-left: 2px solid red; min-height: 1em; }"
    );
}

#[test]
fn lengths_follow_the_zoom_and_rem_is_sixteen_pixels() {
    let out = gtk_css::translate(
        ".x { margin: 1rem 10px 2em 0; font-size: calc(13px * var(--x)) }",
        Origin::Custom,
        0.9,
    );
    assert!(out.css.contains("margin: 14.4px 9px 2em 0;"), "{}", out.css);
    assert!(
        out.css.contains("font-size: calc(11.7px * var(--x));"),
        "{}",
        out.css
    );
}

/// Each with the line and a part of the reason.
fn problems(css: &str) -> Vec<(usize, String, String)> {
    translate(css)
        .problems
        .into_iter()
        .map(|p| (p.line, p.what, p.why))
        .collect()
}

#[test]
fn everything_left_out_is_reported_with_its_line_and_a_reason() {
    for (css, why) in [
        ("a{display:grid}", "change its layout"),
        ("a{flex:1}", "flex or grid"),
        ("a{grid-template-columns:1fr}", "flex or grid"),
        ("a{position:absolute}", "places widgets itself"),
        ("a{top:0}", "places widgets itself"),
        ("a{inset-inline:0}", "places widgets itself"),
        ("a{width:10px}", "min-width"),
        ("a{max-height:10px}", "min-width"),
        ("a{content:'x'}", "add content"),
        ("a{overflow:hidden}", "scrolling"),
        ("a{white-space:nowrap}", "on the widget"),
        ("a{cursor:pointer}", "on the widget"),
        ("a{-webkit-line-clamp:2}", "web browsers"),
        ("a{wibble:1}", "no \"wibble\" property"),
        ("a::before{color:red}", "::before or ::after"),
        ("a:after{color:red}", "::before or ::after"),
        ("::-webkit-scrollbar{color:red}", "no ::-webkit-scrollbar"),
        ("a:has(b){color:red}", "no :has()"),
        ("a:empty{color:red}", "no :empty"),
        ("div{color:red}", "no such element"),
        ("[aria-label='x']{color:red}", "only data- attributes"),
        ("[data-x^='y']{color:red}", "whole value"),
        ("@media (max-width: 1px){a{color:red}}", "queries"),
        ("@font-face{font-family:x}", "fonts"),
        ("@supports (display:grid){a{color:red}}", "@supports"),
        ("a{margin:1vw}", "no \"vw\" unit"),
        ("a{margin:2ch}", "no \"ch\" unit"),
        ("a{margin:env(x)}", "no env()"),
        ("a{color:red !important}", "no !important"),
        ("a{color}", "cannot read this line"),
        ("color:red", "not inside a rule"),
    ] {
        let found = problems(&format!("\n\n{css}"));
        assert!(
            found
                .iter()
                .any(|(line, _, w)| *line == 3 && w.contains(why)),
            "{css}: {found:?}"
        );
    }
}

#[test]
fn what_can_be_kept_of_a_rule_is() {
    let out = translate("a,\ndiv {\n  color: red !important;\n  display: none;\n}\n");
    assert_eq!(out.elements, ".sd-app link {\n  color: red;\n}\n");
    let lines: Vec<usize> = out.problems.iter().map(|p| p.line).collect();
    assert_eq!(lines, [2, 3, 4]);
}

/// Every `url(` in the output is `data:`, and nothing else can read a file.
fn assert_fetches_nothing(css: &str, from: &str) {
    let mut code = String::new();
    // Strings are only text; an address is looked at before its string is skipped.
    let mut chars = css.chars();
    while let Some(c) = chars.next() {
        code.push(c);
        if c == '\\' {
            code.extend(chars.next());
        } else if c == '"' {
            if code.to_ascii_lowercase().ends_with("url(\"") {
                let rest: String = chars.clone().take(5).collect();
                assert!(rest.eq_ignore_ascii_case("data:"), "{from:?} -> {css}");
            }
            while let Some(inner) = chars.next() {
                if inner == '\\' {
                    chars.next();
                } else if inner == '"' {
                    break;
                }
            }
        }
    }
    let code = code.to_ascii_lowercase();
    for (at, _) in code.match_indices("url(") {
        assert!(code[at..].starts_with("url(\""), "{from:?} -> {css}");
    }
    for forbidden in [
        "@import",
        "-gtk-icontheme(",
        "-gtk-scaled(",
        "-gtk-recolor(",
        "image(",
        "image-set(",
        "cross-fade(",
        "src(",
        "element(",
        "/*",
        "*/",
    ] {
        assert!(!code.contains(forbidden), "{forbidden}: {from:?} -> {css}");
    }
}

const FILES: &[&str] = &[
    "a{background-image:url(/etc/passwd)}",
    "a{background-image:url('file:///etc/passwd')}",
    "a{background-image:url(resource:///org/gtk/x.png)}",
    "a{background-image:url(x.png)}",
    "a{background-image:url('')}",
    "a{background-image:url(' data:,x')}",
    "a{background-image:url('\\9 data:,x')}",
    "a{background-image:URL( 'blob:x' )}",
    "a{background-image:u\\72l(x.png)}",
    "a{background-image:\\75\\72\\6c('x.png')}",
    "a{--x:url(x.png); background-image:var(--x)}",
    "a{--x:'x.png'; background-image:url(var(--x))}",
    "a{--u:url; background-image:var(--u)('x.png')}",
    "a{background-image:var(--y, url(x.png))}",
    "a{background-image:url/**/(x.png)}",
    "a{-gtk-icon-source:-gtk-icontheme('x')}",
    "a{--i:-gtk-icontheme('x')}",
    "a{background-image:-gtk-scaled(url(a.png), url(b.png))}",
    "a{background-image:-gtk-recolor(url(a.svg))}",
    "a{background-image:image(url(a.png))}",
    "a{background-image:cross-fade(10% url(a.png), url(b.png))}",
    "@import 'x.css';",
    "@import url(resource:///x.css);",
    "@\\69mport 'x.css';",
    "@keyframes k { from { background-image: url(x.png) } }",
    "a{ { background-image: url(x.png) } }",
    "url(x.png) a{color:red}",
    "a[data-x='url(x.png)']{color:red}",
    "a{color:red}/**//**/*/{background:url(x.png)}",
    "a{margin:1px /**/*/ 2px}",
    "a{margin:1px //**/* url(x.png) */ 2px}",
    "a{font-family:'x\\\"); background:url(x.png); (\"'}",
];

#[test]
fn nothing_in_the_output_reads_a_file_or_the_network() {
    for css in FILES {
        let out = translate(css);
        assert_fetches_nothing(&everything(&out), css);
        // Only an address inside a string is let through without a word.
        let in_a_string = css.starts_with("a{font-family") || css.starts_with("a[data-x=");
        assert!(in_a_string || !out.problems.is_empty(), "{css}: {out:?}");
    }
    let hostile = cases::<String, serde_json::Value>("sanitize");
    for case in &hostile {
        let out = translate(&case.input);
        assert_fetches_nothing(&everything(&out), &case.input);
    }
    // An inline image is not a fetch.
    let inline = "box { background-image: url(data:image/png;base64,AAAA) }";
    assert!(clean(inline).contains("url(\"data:image/png;base64,AAAA\")"));
}

#[test]
fn deeply_nested_css_is_no_trouble() {
    for css in [
        "a{".repeat(50_000),
        format!("a{{margin:{}1px}}", "calc(".repeat(50_000)),
        "(".repeat(100_000),
        ":is(".repeat(20_000),
        "a:is(.a,.b,.c):is(.a,.b,.c):is(.a,.b,.c):is(.a,.b,.c){color:red}".to_owned(),
    ] {
        assert!(!translate(&css).problems.is_empty());
    }
}

#[test]
fn a_token_value_cannot_leave_its_declaration() {
    let appearance = Appearance {
        accent: Some("red; } * { opacity: 0".to_owned()),
        ..Appearance::default()
    };
    let out = gtk_css::stylesheet(&appearance, "", false);
    assert!(!everything(&out).contains("opacity: 0"), "{}", out.css);
    assert!(out.problems.iter().any(|p| p.origin == Origin::Theme));
}

#[test]
fn the_stylesheet_carries_tokens_theme_and_custom_css_in_the_web_order() {
    let appearance = Appearance {
        theme_id: "high-contrast".to_owned(),
        custom_css: ":root { --snowdrop-radius-md: 3px }".to_owned(),
        plugin_css: ".p { color: red }".to_owned(),
        shell: Shell::Tui,
        reduced_motion: ReducedMotion::System,
        ..Appearance::default()
    };
    let out = gtk_css::stylesheet(&appearance, "", true);
    assert_eq!(out.problems, []);
    let css = &out.css;
    let at = |needle: &str| {
        css.find(needle)
            .unwrap_or_else(|| panic!("{needle}: {css}"))
    };
    let order = [
        at("--snowdrop-bg-chat: #1a1d23;"),
        at(":root.data-shell-tui {"),
        at(":root:not(.data-reduced-motion-off) {"),
        at("--snowdrop-bg-chat: #000000;"),
        at("--snowdrop-shadow-menu: 0 0 0 1.8px #ffffff;"),
        at(".p {"),
        at("--snowdrop-radius-md: 2.7px;"),
    ];
    assert!(order.is_sorted(), "{order:?}");
    // Zoomed by the 0.9 base, and `ch` in the monospace shell's own terms.
    assert!(css.contains("--snowdrop-rail-width: 14.4em;"), "{css}");
    assert!(css.contains("--snowdrop-space-3: 7.2px;"));
    for token in Token::ALL {
        assert!(css.contains(&format!("  {}: ", token.css_var())), "{token}");
    }
    let classes = gtk_css::window_classes(&appearance);
    for class in ["data-shell", "data-shell-tui", "data-theme-kind-dark"] {
        assert!(classes.iter().any(|c| c == class), "{classes:?}");
    }
    assert_eq!(gtk_css::hook_class("message"), "sd-message");
    assert_eq!(
        gtk_css::attribute_class("data-status", Some("read")),
        "data-status-read"
    );
}

#[test]
fn a_problem_in_custom_css_names_it() {
    let appearance = Appearance {
        custom_css: "a {\n  position: fixed;\n}".to_owned(),
        ..Appearance::default()
    };
    let problems = gtk_css::stylesheet(&appearance, "", false).problems;
    let expected = Problem {
        origin: Origin::Custom,
        line: 2,
        what: "position: fixed".to_owned(),
        why: "GTK places widgets itself, so position and offsets have no effect".to_owned(),
    };
    assert_eq!(problems, [expected]);
}

#[test]
fn nested_selector_lists_do_not_multiply_without_end() {
    let list: Vec<String> = (0..40).map(|n| format!(".c{n}")).collect();
    let mut css = String::new();
    for _ in 0..8 {
        css.push_str(&list.join(","));
        css.push('{');
    }
    css.push_str("color: red");
    let out = translate(&css);
    assert!(out.css.len() < 100_000, "{}", out.css.len());
    assert!(out.problems.iter().any(|p| p.why.contains("too many")));
}

#[test]
fn a_sheet_of_gtks_own_is_only_scaled() {
    let css = "/* 2 px */ a { margin: -4px 0 1.5px; color: @px; top: calc(1px + var(--px)); }";
    let half = "/* 2 px */ a { margin: -2px 0 0.75px; color: @px; top: calc(0.5px + var(--px)); }";
    assert_eq!(snowdrop_theme::gtk_css::zoomed(css, 0.5), half);
    assert_eq!(snowdrop_theme::gtk_css::zoomed(css, 1.0), css);
}
