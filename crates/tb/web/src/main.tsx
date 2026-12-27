import { createRoot } from "react-dom/client";
import "../../../../design/foundation.css";
import "./styles/shell.css";
import "./styles/side.css";
import "./styles/command.css";
import "./styles/agents.css";
import "./styles/popup.css";
import "./styles/sheets.css";
import "./styles/board.css";
import "./styles/pages.css";
import "./styles/tables.css";
import App from "./App";
import { applySavedTheme } from "./theme";

applySavedTheme();
createRoot(document.getElementById("root")!).render(<App />);
