# Scheduler and world actions: every drone works its own columns, moving,
# tilling, planting and harvesting. Single-drone boards run one worker.
def worker(x, passes):
	while get_pos_x() != x:
		move(East)
	total = 0
	for p in range(passes):
		for i in range(get_world_size()):
			if can_harvest():
				harvest()
				total += 1
			if get_ground_type() != Grounds.Soil:
				till()
			plant(Entities.Bush)
			move(North)
	return total

handles = []
size = get_world_size()
for x in range(1, size):
	if num_drones() < max_drones():
		handles.append(spawn_drone(worker, x, 60))
total = worker(0, 60)
for handle in handles:
	if handle != None:
		total += wait_for(handle)
quick_print(total)
