# Deep copies and garbage: large constant tables reachable from every
# drone, and mutable state handed down a chain of short-lived drones that
# each change it, plus results copied back through wait_for.
NEIGHBORS = []
for c in range(1024):
	row = []
	for d in (-33, -32, -31, -1, 1, 31, 32, 33):
		if 0 <= c + d and c + d < 1024:
			row.append(c + d)
	NEIGHBORS.append(row)
REGIONS = []
for r in range(16):
	cells = set()
	for c in range(r * 64, r * 64 + 64):
		cells.add(c)
	REGIONS.append(cells)
LABELS = {}
for c in range(1024):
	LABELS[c] = (c % 32, c // 32)

def step(state, depth):
	known = state[0]
	queue = state[1]
	for i in range(40):
		cell = (depth * 37 + i * 11 + state[2]) % 1024
		known[cell] = len(NEIGHBORS[cell])
		if cell in REGIONS[cell // 64]:
			queue.append(LABELS[cell])
	if depth > 0:
		child = spawn_drone(step, (known, queue, state[2]), depth - 1)
		if child != None:
			return wait_for(child)
	return (known, queue, state[2])

def chain(seed):
	total = 0
	for rep in range(30):
		result = step(({}, [], seed + rep), 24)
		total += len(result[0]) + len(result[1])
	return total

handles = []
for k in range(8):
	handle = spawn_drone(chain, k)
	if handle != None:
		handles.append(handle)
total = chain(99)
for handle in handles:
	total += wait_for(handle)
quick_print(total)
