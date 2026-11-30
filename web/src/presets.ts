// Presets converted from examples/*.toml. Ranges are illustrative placeholders.
import { Spot, emptyStreet } from "./spot";

const sz = (bet: string, raise: string, allin: boolean) => ({ bet, raise, allin });

export const PRESETS: { name: string; spot: Spot }[] = [
  {
    name: "River polarized (JJ vs KK,65s)",
    spot: {
      board: ["Kh", "Qd", "7c", "4s", "2h"],
      oop_range: "JJ",
      ip_range: "KK,65s",
      starting_pot: 100,
      effective_stack: 100,
      flop: emptyStreet(),
      turn: emptyStreet(),
      river: { oop: sz("", "", false), ip: sz("100", "", false) },
      max_raises: 3,
      allin_threshold: 0.67,
      iterations: 2000,
      target_exploitability_pct: 0.05,
      check_every: 200,
      max_memory_gb: 20,
    },
  },
  {
    name: "Turn SRP (BTN vs BB, Ks 7d 2c 9h)",
    spot: {
      board: ["Ks", "7d", "2c", "9h"],
      oop_range:
        "K2s-KJs,K8o-KJo,77,22,72s,A7s,87s,97s,T9s,98s,T7s,J9s,JTs,QJs,Q9s,A2s-A5s,64s,65s,75s,86s,76s,A9o,T9o,98o",
      ip_range: "AA-QQ,AK,KQ,KJ,KT,K9s,77,99,A7s,87s,98s,T9s,JTs,QJs,A2s-A5s,65s,76s,A9s,ATs,QTs,J9s",
      starting_pot: 9.13,
      effective_stack: 95.67,
      flop: emptyStreet(),
      turn: { oop: sz("50", "75", true), ip: sz("50, 100", "75", true) },
      river: { oop: sz("50, 100", "75", true), ip: sz("50, 100", "75", true) },
      max_raises: 3,
      allin_threshold: 0.67,
      iterations: 1000,
      target_exploitability_pct: 0.3,
      check_every: 25,
      max_memory_gb: 20,
    },
  },
  {
    name: "Flop SRP (BTN vs BB, Ks 7d 2c)",
    spot: {
      board: ["Ks", "7d", "2c"],
      oop_range:
        "22-JJ,A2s-AQs,K2s-KQs,Q4s-QJs,J6s-JTs,T6s-T9s,96s-98s,85s-87s,74s-76s,63s-65s,53s-54s,43s,A8o-AJo,K9o-KJo,Q9o-QJo,J9o-JTo,T9o,98o",
      ip_range: "22+,A2s+,K2s+,Q5s+,J7s+,T7s+,96s+,86s+,75s+,65s,54s,A5o+,K9o+,Q9o+,J9o+,T9o",
      starting_pot: 5.5,
      effective_stack: 97.5,
      flop: { oop: sz("", "60", true), ip: sz("33, 75", "60", true) },
      turn: { oop: sz("66", "75", true), ip: sz("66", "75", true) },
      river: { oop: sz("75", "75", true), ip: sz("75", "75", true) },
      max_raises: 2,
      allin_threshold: 0.67,
      iterations: 1000,
      target_exploitability_pct: 0.5,
      check_every: 10,
      max_memory_gb: 20,
    },
  },
];
