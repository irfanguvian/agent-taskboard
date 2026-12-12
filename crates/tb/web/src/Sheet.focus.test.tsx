import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import Sheet from "./Sheet";

describe("Sheet focus", () => {
  it("M5: when the content switches and the focused button is gone, Escape still closes the sheet", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const { rerender } = render(
      <Sheet label="Lead" onClose={onClose}>
        <button type="button">Open ticket</button>
      </Sheet>,
    );
    screen.getByRole("button", { name: "Open ticket" }).focus();
    rerender(
      <Sheet label="Ticket" onClose={onClose}>
        <p>Ticket</p>
      </Sheet>,
    );
    await user.keyboard("{Escape}");
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("M5: Tab skips a hidden panel and stays inside the sheet", async () => {
    const user = userEvent.setup();
    render(
      <Sheet label="Lead" onClose={() => undefined}>
        <button type="button">First</button>
        <button type="button">Last</button>
        <div hidden>
          <button type="button">Hidden</button>
        </div>
      </Sheet>,
    );
    screen.getByRole("button", { name: "Last" }).focus();
    await user.tab();
    expect(screen.getByRole("button", { name: "First" })).toHaveFocus();
  });
});
