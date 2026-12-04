# Short-time self-play

Before the first public release, we compared a search revision with an earlier engine build at 40 ms per move. Each engine used one thread and 64 MB of hash. The engines swapped colors on each opening start, and games had a 200-half-move cap.

| Opening suite | Games | Search revision vs. earlier build | 95% interval for the search revision's score share |
| --- | ---: | ---: | ---: |
| General | 64 | 35–29 | 46.1–63.3% |
| Targeted | 64 | 34½–29½ | 48.4–59.4% |

Intervals use bootstrap resampling by opening start. Both include an even score. These small self-play matches give no reliable estimate of an Elo gain. Move replay confirmed that all 144 games in the experiment, including the 16-game preliminary match, were legal.

The historical comparison used two earlier binaries. For a new paired comparison, see `scripts/selfplay.ps1` and the two fixtures in `openings/`.
