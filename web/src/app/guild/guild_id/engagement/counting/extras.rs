use topcoat::Result;
use topcoat::context::Cx;
use topcoat::view::{View, ViewExt, component, view};

use super::HELP;

#[component]
pub(super) async fn help_section(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <section
            class="settings-section"
            id=(HELP)
            aria-labelledby="counting-math-title"
        >
            <h2 class="label" id="counting-math-title">"Math input"</h2>
            <ul>
                <li>
                    "Operators: + - * / % ^ and ! (factorial), with x, \u{d7}, \u{b7}, \u{f7} and mod as aliases."
                </li>
                <li>
                    "Fractions and decimals are exact: 7/2 + 1/2 counts as 4, 0.1 + 0.2 as 0.3."
                </li>
                <li>"Repeating decimals: 0.(3) or 0.\\overline{3} is 1/3."</li>
                <li>
                    "Functions: sqrt, cbrt, abs, min, max, gcd, lcm; |x| for absolute value."
                </li>
                <li>"Hex, binary and octal literals: 0x1F, 0b101, 0o17."</li>
                <li>
                    "LaTeX: \\frac{a}{b}, \\sqrt{x}, \\sqrt[n]{x}, \\cdot, \\times, \\div, \\left( \\right), optionally wrapped in $\u{2026}$, $$\u{2026}$$, \\(\u{2026}\\) or \\[\u{2026}\\]."
                </li>
                <li>
                    "The result must be a whole number. Math works only in the Decimal and Decimals number systems with Accept math expressions on."
                </li>
                <li>
                    "With Zayden Pro and the rendered-math rule on, Zayden replies with an image of the typeset sum."
                </li>
            </ul>
        </section>
    }
    .boxed())
}
