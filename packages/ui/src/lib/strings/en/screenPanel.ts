export const strings = {
  /** The Screen panel: the program an agent runs on a screen of its own, a game most often. */
  screenPanel: {
    empty: 'Nothing on the screen yet. As soon as the agent starts a game or a program, it shows here.',
    ended: '{title} is over. The next one shows here by itself.',
    starting: 'The picture is on its way',
    failed: 'The screen does not show: {reason}. Boite tries again by itself.',
    image: 'Live screen of {title}',
    /** What the person does now, always on the bar. */
    watching: 'You are watching', yours: 'You have control', theirs: 'Controlled from another device',
    take: 'Take control', give: 'Give back',
    /** Under the screen while they have control. */
    desk: 'Every key goes to the screen. Press Escape twice to give control back.',
    away: 'Click the screen to type in it again.',
    touch: 'Touch the screen to click, slide to drag.',
    escape: 'Escape', space: 'Space', up: 'Up', down: 'Down', left: 'Left', right: 'Right'
  }
} as const;
