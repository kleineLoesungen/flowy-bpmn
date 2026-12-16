/** All user-facing texts of the editor, kept in `messages/de.ts`. */
import { de } from './messages/de';

export const messages = de;

export type StaticMessage = {
  [Key in keyof typeof messages]: (typeof messages)[Key] extends string ? Key : never;
}[keyof typeof messages];
