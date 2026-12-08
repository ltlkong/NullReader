/**
 * A text set in another language than the English it is written from: the same keys, each a
 * string. A plural's `_one` form may be left out, for a language that has no such form.
 */
export type Translation<T> = {
  [K in keyof T as K extends `${string}_one` ? never : K]: T[K] extends string
    ? string
    : Translation<T[K]>;
} & {
  [K in keyof T as K extends `${string}_one` ? K : never]?: string;
};
