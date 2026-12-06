export function errorTitle(status: number): string {
	if (status === 404) return 'Page not found';
	if (status === 403) return 'Not allowed';
	return 'Something went wrong';
}
