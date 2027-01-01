// id of the one open "?" box (null = none); opening another closes this one
export const tips = $state<{ open: string | null }>({ open: null });
