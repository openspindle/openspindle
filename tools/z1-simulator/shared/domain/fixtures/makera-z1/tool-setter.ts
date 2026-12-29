/*
 * The Z1's tool setter, as the simulator needs it: how near its centre a tool touches it. Where
 * a tool meets it is the simulated machine's own (`sensorZ` in automation.ts), which M499 reports.
 *
 * Nothing imported, so the Z1 simulator can use it as it is.
 */

/** A tool on the setter touches it within this distance of its centre. */
export const SETTER_RADIUS = 5
