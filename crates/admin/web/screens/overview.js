// Overview. Its routes are in src/screens/overview.rs.
import { notBuilt } from "../lib.js";
import { restartButton } from "../restart.js";

export default {
  title: "Overview",
  under: "",
  show(root, page) {
    page.head.append(restartButton(page));
    notBuilt(root);
  },
};
