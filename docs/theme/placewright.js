// Names the links to the pages before and after, which mdBook gives only an arrow, by
// what the list of pages calls them; and calls our dark theme Dark.
for (const link of document.querySelectorAll(".mobile-nav-chapters")) {
    const page = [...document.querySelectorAll("#mdbook-sidebar .chapter-link-wrapper > a")]
        .find((a) => a.href.split("#")[0] === link.href);
    if (page) {
        const way = document.createElement("small");
        way.textContent = link.rel.startsWith("prev") ? "Previous" : "Next";
        link.replaceChildren(way, page.textContent.trim());
    }
}
document.getElementById("mdbook-theme-navy").textContent = "Dark";
document.getElementById("mdbook-searchbar").placeholder = "Search the documentation";
