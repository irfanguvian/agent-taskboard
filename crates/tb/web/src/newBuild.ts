const RETRY_MS = 15_000;
const WORD_FIELDS = "textarea, input:not([type=checkbox]):not([type=radio]):not([type=hidden])";

async function isNewBuild(): Promise<boolean> {
  const script = document.querySelector<HTMLScriptElement>("script[type=module][src]");
  if (script === null) return false;
  try {
    const answer = await fetch("/", { cache: "no-store" });
    return answer.ok && !(await answer.text()).includes(new URL(script.src).pathname);
  } catch {
    return false;
  }
}

function isInUse(): boolean {
  const fields = document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>(WORD_FIELDS);
  return document.querySelector("[role=dialog]") !== null || [...fields].some((field) => field.value.trim() !== "");
}

function reloadWhenFree(reload: () => void) {
  if (isInUse()) setTimeout(() => reloadWhenFree(reload), RETRY_MS);
  else reload();
}

export async function switchToNewBuild(reload: () => void): Promise<void> {
  if (await isNewBuild()) reloadWhenFree(reload);
}
