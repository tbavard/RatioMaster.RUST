/** Simple 16×16 stroke icons in the spirit of Fluent UI System Icons. */
export const icons = {
  add: "M8 3v10M3 8h10",
  play: "M5 3.5v9l7-4.5z",
  stop: "M4.5 4.5h7v7h-7z",
  refresh: "M12.5 8a4.5 4.5 0 1 1-1.32-3.18M12.5 2.5v3h-3",
  delete: "M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.6 8.5h5.8l.6-8.5M7 7v4M9 7v4",
  chevron: "M4.5 6.5 8 10l3.5-3.5",
  chevronRight: "M6.5 4.5 10 8l-3.5 3.5",
  download: "M8 2.5v8M4.5 7 8 10.5 11.5 7M3 13.5h10",
  list: "M3 4.5h10M3 8h10M3 11.5h7",
  help: "M8 14A6 6 0 1 0 8 2a6 6 0 0 0 0 12zM6.3 6.3a1.8 1.8 0 1 1 2.6 1.6c-.6.3-.9.7-.9 1.3v.3M8 11.3v.2",
  settings:
    "M8 10a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM8 1.5l1.2 1.6 2-.4.4 2 1.7 1.1-.9 1.8.9 1.8-1.7 1.1-.4 2-2-.4L8 14.5l-1.2-1.6-2 .4-.4-2-1.7-1.1.9-1.8-.9-1.8 1.7-1.1.4-2 2 .4z",
  copy: "M5.5 5.5h7v8h-7zM3.5 10.5v-8h7",
  save: "M3 3h8.5L13 4.5V13H3zM5.5 3v3h5V3M5 13V9h6v4",
  clear: "M4 4l8 8M12 4l-8 8",
  search: "M7 11.5a4.5 4.5 0 1 0 0-9 4.5 4.5 0 0 0 0 9zM10.3 10.3 13.5 13.5",
  lock: "M4.5 7h7v6.5h-7zM6 7V5a2 2 0 1 1 4 0v2",
  info: "M8 14A6 6 0 1 0 8 2a6 6 0 0 0 0 12zM8 7.5v4M8 5v.2",
  menu: "M2.5 4.5h11M2.5 8h11M2.5 11.5h11",
  sort: "M5 3v10M2.5 10.5 5 13l2.5-2.5M11 13V3M8.5 5.5 11 3l2.5 2.5",
  file: "M4 2h5.5L12 4.5V14H4zM9.5 2v2.5H12",
};

export type IconName = keyof typeof icons;
