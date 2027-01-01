"""Check annotation reflow in page-preview output. See ACCESSIBILITY.md for setup."""
import argparse
from pathlib import Path

from playwright.sync_api import sync_playwright

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("preview", type=Path)
parser.add_argument("--chromium", help="optional Chromium executable")
args = parser.parse_args()

with sync_playwright() as p:
    browser = p.chromium.launch(executable_path=args.chromium)
    print("Chromium", browser.version)
    page = browser.new_page(viewport={"width": 320, "height": 800})
    page.set_content(args.preview.read_text())
    # Keep the emitted layout stylesheet and isolate each panel from the preview shell.
    panels = page.locator(".browse-annotations").evaluate_all(
        "els => els.map(el => el.outerHTML)"
    )
    layout = page.locator("style").nth(1).inner_text()
    failures = []
    for kind in ("browse-annotate", "browse-finding-pending", "browse-finding-declined"):
        panel = next(html for html in panels if kind in html)
        page.set_content(
            "<!doctype html><style>body{margin:1rem;font-family:system-ui}</style>"
            f"<style>{layout}</style>{panel}"
        )
        # Simulate drift without changing the source file or the fixture graph.
        page.locator(".browse-annotation").first.evaluate("""card => {
            card.classList.add('browse-annotation-orphaned');
            card.querySelector('.browse-annotation-line')?.remove();
            const flag = card.querySelector('.browse-annotation-flag') ||
                card.appendChild(document.createElement('span'));
            flag.className = 'browse-annotation-flag';
            flag.textContent = 'orphaned — quote no longer in the current content';
            card.querySelectorAll('details').forEach(d => d.open = true);
        }""")
        for size in (16, 20, 32):
            page.evaluate("size => document.documentElement.style.fontSize = size + 'px'", size)
            for case in ("flag", "quote", "path", "body"):
                if case == "path" and kind == "browse-annotate":
                    continue  # File cards omit the path. Queue cards include it.
                field = page.locator(f".browse-annotation-{case}").first
                original = field.inner_text()
                if case != "flag":
                    field.evaluate("(el, text) => el.textContent = text",
                                   ("src/" if case == "path" else "") + "x" * 120)
                result = page.evaluate("""() => {
                    const panel = document.querySelector('.browse-annotations');
                    const outside = [...panel.querySelectorAll('*')].filter(el => {
                        const rect = el.getBoundingClientRect();
                        const parent = el.parentElement.getBoundingClientRect();
                        return rect.width && (rect.left < parent.left - 1 ||
                                               rect.right > parent.right + 1);
                    });
                    return {width: document.documentElement.scrollWidth,
                            overflow: panel.scrollWidth - panel.clientWidth,
                            outside: outside.map(el => el.className || el.tagName)};
                }""")
                if result["width"] != 320 or result["overflow"] or result["outside"]:
                    failures.append((kind, size, case, result))
                field.evaluate("(el, text) => el.textContent = text", original)
    browser.close()
assert not failures, failures
