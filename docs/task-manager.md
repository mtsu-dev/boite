# Task manager

Open Settings, Task manager to find out which agent is using memory or CPU.
Select the affected machine, then find the agent in the list. To investigate
a single conversation, open [Processes](#one-conversations-processes) in its
panel.

## Open the task manager

1. Open Settings, Task manager. A card shows each connected machine: CPU and
   GPU over the last minute, memory with the share Boite's agents hold, and
   the free space and size of each fixed disk, in red when less than 10% is
   free. The line under the machine's name gives its system, processor and GPU
   names.
2. The list below shows the live processes of a machine, grouped by agent.
   With several machines, pick a machine's card to list its own. A sign-in
   Boite runs for a provider is listed as Sign-in under the provider's name;
   it ends with its sign-in, not from here.
3. Use Find an agent to search (its X clears the search), and Sort by usage to order them by Most
   memory, Most CPU, Most disk activity or Most network activity. Most GPU
   is added on a machine that measures each agent's GPU share.
4. To end an agent's work, press Stop processes and confirm. Every process of
   that conversation stops, and its turn ends as with Stop: it does not resume
   by itself.

To stop all the agents at once, on every connected machine, open the command
palette (Ctrl+K, or the magnifying glass on a phone) and choose Stop every agent.
It says how many conversations are at work, or go on by themselves later, and
asks before it stops them, subagents included. One that waits for its usage
limit to reset no longer goes on by itself. The conversations stay, and you can
go on in them. A prompt held for you after a long absence stays held.

The view updates every 2 seconds while it is on screen. On a paired phone you
can read the same numbers and open the agent's conversation, but not stop
processes. A machine with an older Boite asks you to update it.

![Task manager showing a machine and its agents](images/settings-task-manager.png)

## Read the numbers

- CPU is a share of all the machine's logical processors.
- Memory is what the processes hold now, not what they used over time.
- Not available means no measurement, not zero. A total that covers only some
  agents says so.
- Disk is reads and writes seen while the view is open. It is not folder size.
- Network is TCP traffic seen while the view is open. Brief connections and
  UDP traffic can be missed.
- An agent's GPU share is measured on Windows only.

What Boite measures for the whole machine depends on the system:

| System | Machine CPU and memory | GPU | Disks |
| --- | --- | --- | --- |
| Windows | Yes | Yes, with each agent's share | Fixed drives |
| Linux | Yes | NVIDIA and AMD cards; other cards listed without a load | Disk file systems |
| macOS | Yes | Not measured | `/` and `/Volumes` |

## One conversation's processes

The panel's Processes surface lists the processes of the conversation on screen,
running ones first, then recent starts. Boite's own Git reads of the
conversation's folder are not listed. Each row shows its command under the
program's name, how long it ran and its peak memory. The same command that ended the same way several times is one row,
marked with its number of runs. Expand a row for its command, process IDs,
CPU time and I/O, and its path when it was started by one. The header says All child processes tracked on Windows,
or Limited process tracking elsewhere; open it to read what this machine can
see.

## Protect the machine

The protections below are on by default.

### Peace and quiet

These apply when the agents run on Windows. The first two are in Settings,
General, Windows and sound, the third in Settings, Memory and processes, Task
manager.

- Keep agent windows out of the foreground: a window an agent opens is sent
  behind, and Boite tries to give the focus back to the window you were in.
- Mute agent audio: sounds from agent processes are muted. A sound you muted
  yourself stays muted when Boite lets go.
- Stop what agents leave running: ten seconds after a turn, a process whose
  parent has exited is stopped.

### Keeping the machine awake

Keep this machine awake while agents work: the machine that runs the agents
does not go to sleep while a turn runs or waits in the queue, even with the
app closed. A conversation waiting for your answer does not keep it awake, and
the screen may still turn off. It is on by default, in Settings, Memory and
processes, Task manager. On a machine with nothing to hold it awake
(Linux without systemd), the switch says so under its name.

### Resource limits

![Memory and processes settings with the resource limits for one machine](images/settings-resources.png)

These are in Settings, Memory and processes, Resource limits.

- Protect available memory: over a limit, Boite stops the largest process
  tree an agent started, never the agent itself. Off also lifts the Windows
  memory caps.
- CPU cap, %: for all agents together. 0 means no cap. Windows only.
- Memory budget for all agents, %: from 10 to 90%. The default is 60%.
- Memory cap per conversation, MB: empty or 0 takes half the agents' budget,
  shown in the field. A cap above the budget applies as the budget, and the
  page says so. A plugin's desktop app is not a conversation: only the budget
  and the reserve apply to it.
- Memory reserved for other apps, MB: 0 uses 10% of RAM, at least 3072 MB.
  Below 12288 MB of RAM it uses 25%. A reserve above the memory free now is
  flagged under the field, and the protection status reads Memory limit
  crossed until that much is free.

The lines under the fields give the result in MB for the saved values: while
a field holds a new value, they wait for it to be saved. A typed value is
saved when you leave the field, after a short pause, or when the window
closes. With protection off, the Memory table shows the agents' use and the
available memory without a budget or a reserve.

The values beside the memory fields show the limits in GB. The bar shows
one conversation's cap within the agents' budget and the memory reserved
for other apps at the other end.

When Boite stops a process, a card "A process was stopped to free memory"
appears in the notification corner, whichever page or conversation is open.
It names the process, its size and the limit it crossed, with a Memory
settings button. Several stops at once list their processes behind the "i". Close it with its X or
Escape. A program that comes straight back, such as the agent's browser, is
stopped at most 3 times in a row; after that Boite leaves it running until
the conversation stays under its limit for a minute. Once you close the card,
more stops of the same program in the next minute do not bring it back. Memory settings names the conversation's last stop and the limit it
crossed, above the caps. Only the owner changes these settings: a paired
phone cannot.

## On Linux and macOS

- The memory guard works everywhere. The CPU cap, the foreground guard, the
  audio mute and Stop what agents leave running are Windows only. All four
  are greyed out there, with "Works only on a Windows machine".
- On Linux, when a system memory limit slows a conversation's processes
  instead of failing them, Boite tells you and the agent in the chat. It
  stops nothing for that.
- On macOS, an agent's memory is its processes' physical footprint.

## Going further

- [The right panel](panel.md): the Processes surface beside the chat.
- [Terminal](terminal.md): your own shells, kept apart from the agent's work.
- [Machines](machines.md): connect other machines and see them here.
- [Usage](usage.md): tokens, cost and subscription limits.
- See the technical reference on [trace, caps and guards](internals/trace.md),
  [Linux and macOS readiness](internals/portability.md)
