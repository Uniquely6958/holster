#include <stdio.h>
#include <string.h>

void print_help() {
	printf("Usage: holster [options]\n");
	printf("Options:\n");
	printf("  -h, --help    Show this help message\n");
}



int main(int argc, char *argv[]) {
	// print help message
	if (argc > 1 && (strcmp(argv[1], "-h") == 0 || strcmp(argv[1], "--help") == 0)) {
		print_help();
		return 0;
	}
	// check config file provided with -c or --config
	if (argc > 2 && (strcmp(argv[1], "-c") == 0 || strcmp(argv[1], "--config") == 0)) {
		printf("Using config file: %s\n", argv[2]);
		
	}
	return 0;
}